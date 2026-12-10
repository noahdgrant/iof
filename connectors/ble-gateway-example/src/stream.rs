//! A radio on the far side of a byte stream: the Zephyr gateway's board, which does the
//! GATT client's work and relays chunks to this program in frames, as "The gateways" in
//! design/ble/v1.md says. The stream is a UART, or a socket in tests.

use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{Mutex, mpsc};

use crate::frame::{Control, Reassembler, chunks};
use crate::gateway::{LinkError, Peripheral, Radio};
use crate::iof::log;

/// Board to host: a device connected. Body: the largest chunk payload the radio takes, as
/// 16 bits big-endian, the connection's number, one byte, then the device ID, UTF-8. Each
/// frame of type 129, 130 or 131 starts its body with that number, so that a frame the host
/// sent for a device that has gone is never applied to the next one.
pub const CONNECTED: u8 = 1;
/// Board to host: one chunk of the device's report, as notified.
pub const REPORT_CHUNK: u8 = 2;
/// Board to host: the device disconnected.
pub const DISCONNECTED: u8 = 3;
/// Board to host: the last frame of type 129 or 130 was written to the device.
pub const DONE: u8 = 4;
/// Board to host: the last frame of type 129 or 130 could not be written; the device
/// refused it or the link failed.
pub const FAILED: u8 = 5;
/// Host to board: one chunk, to write to Flag Set.
pub const FLAG_SET_CHUNK: u8 = 129;
/// Host to board: one opcode, to write to Control.
pub const CONTROL: u8 = 130;
/// Host to board: disconnect the device.
pub const DISCONNECT: u8 = 131;

/// Writes one frame: the length of what follows as 16 bits big-endian, the type, the body.
pub async fn write_frame<W: AsyncWrite + Unpin>(
    writer: &mut W,
    kind: u8,
    body: &[u8],
) -> std::io::Result<()> {
    let length = u16::try_from(body.len() + 1)
        .map_err(|_| std::io::Error::other("a frame holds at most 65534 bytes of body"))?;
    let mut frame = length.to_be_bytes().to_vec();
    frame.push(kind);
    frame.extend_from_slice(body);
    writer.write_all(&frame).await?;
    writer.flush().await
}

/// Reads one frame, or `None` at the end of the stream. A frame of no bytes is skipped.
pub async fn read_frame<R: AsyncRead + Unpin>(
    reader: &mut R,
) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    loop {
        let mut length = [0u8; 2];
        match reader.read_exact(&mut length).await {
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(error),
        }
        let mut frame = vec![0u8; usize::from(u16::from_be_bytes(length))];
        reader.read_exact(&mut frame).await?;
        if let Some((&kind, body)) = frame.split_first() {
            return Ok(Some((kind, body.to_vec())));
        }
    }
}

type Writer = Arc<Mutex<Box<dyn AsyncWrite + Send + Unpin>>>;

/// How the board answered a write.
type Answers = mpsc::UnboundedReceiver<bool>;

/// The device the board is connected to.
pub struct StreamPeripheral {
    id: String,
    payload: usize,
    number: u8,
    reports: Reassembler,
    notifications: mpsc::UnboundedReceiver<Vec<u8>>,
    answers: Answers,
    writer: Writer,
    timeout: Duration,
}

impl StreamPeripheral {
    /// Sends a frame the board answers with Done or Failed, and waits for the answer, so
    /// the board sees one write at a time.
    async fn write(&mut self, kind: u8, body: &[u8]) -> Result<(), LinkError> {
        let mut numbered = vec![self.number];
        numbered.extend_from_slice(body);
        write_frame(&mut *self.writer.lock().await, kind, &numbered)
            .await
            .map_err(|error| LinkError(format!("the board's stream failed: {error}")))?;
        match tokio::time::timeout(self.timeout, self.answers.recv()).await {
            Ok(Some(true)) => Ok(()),
            Ok(Some(false)) => Err(LinkError("the device refused the write".into())),
            Ok(None) => Err(LinkError("the device has gone".into())),
            Err(_) => Err(LinkError(
                "the board did not answer the write in time".into(),
            )),
        }
    }
}

impl Peripheral for StreamPeripheral {
    async fn device_id(&mut self) -> Result<String, LinkError> {
        Ok(self.id.clone())
    }

    async fn next_report(&mut self) -> Result<Option<Vec<u8>>, LinkError> {
        while let Some(chunk) = self.notifications.recv().await {
            if let Ok(Some(message)) = self.reports.push(&chunk) {
                return Ok(Some(message));
            }
        }
        Ok(None)
    }

    async fn write_flag_set(&mut self, set: &[u8]) -> Result<(), LinkError> {
        for chunk in chunks(set, self.payload) {
            self.write(FLAG_SET_CHUNK, &chunk).await?;
        }
        Ok(())
    }

    async fn control(&mut self, opcode: Control) -> Result<(), LinkError> {
        self.write(CONTROL, &[opcode as u8]).await
    }

    async fn disconnect(&mut self) {
        let _ = write_frame(&mut *self.writer.lock().await, DISCONNECT, &[self.number]).await;
    }
}

/// The board's devices, one connection at a time.
pub struct StreamRadio {
    connections: mpsc::UnboundedReceiver<StreamPeripheral>,
}

impl Radio for StreamRadio {
    type Device = StreamPeripheral;

    async fn accept(&mut self) -> Result<Option<StreamPeripheral>, LinkError> {
        Ok(self.connections.recv().await)
    }
}

/// Reads frames from the board on `reader` and writes to it on `writer`. A report longer
/// than `report_limit` bytes is dropped, and a write the board does not answer within
/// `write_timeout` fails. The radio ends when the stream does.
pub fn stream_radio<R, W>(
    mut reader: R,
    writer: W,
    report_limit: usize,
    write_timeout: Duration,
) -> StreamRadio
where
    R: AsyncRead + Send + Unpin + 'static,
    W: AsyncWrite + Send + Unpin + 'static,
{
    let writer: Writer = Arc::new(Mutex::new(Box::new(writer)));
    let (connections, accepted) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        let mut current: Option<(mpsc::UnboundedSender<Vec<u8>>, mpsc::UnboundedSender<bool>)> =
            None;
        loop {
            match read_frame(&mut reader).await {
                Ok(Some((CONNECTED, body))) => {
                    let Some(([high, low, number], id)) = body.split_first_chunk::<3>() else {
                        log("the board sent a Connected frame with no chunk size or number");
                        continue;
                    };
                    let payload = usize::from(u16::from_be_bytes([*high, *low]));
                    let Ok(id) = String::from_utf8(id.to_vec()) else {
                        log("the board sent a device ID that is not UTF-8");
                        continue;
                    };
                    if payload == 0 {
                        log("the board sent a chunk size of 0");
                        continue;
                    }
                    let (sender, notifications) = mpsc::unbounded_channel();
                    let (answer, answers) = mpsc::unbounded_channel();
                    current = Some((sender, answer));
                    let _ = connections.send(StreamPeripheral {
                        id,
                        payload,
                        number: *number,
                        reports: Reassembler::new(report_limit),
                        notifications,
                        answers,
                        writer: writer.clone(),
                        timeout: write_timeout,
                    });
                }
                Ok(Some((REPORT_CHUNK, chunk))) => {
                    if let Some((sender, _)) = &current {
                        let _ = sender.send(chunk);
                    }
                }
                Ok(Some((kind @ (DONE | FAILED), _))) => {
                    if let Some((_, answer)) = &current {
                        let _ = answer.send(kind == DONE);
                    }
                }
                Ok(Some((DISCONNECTED, _))) => current = None,
                Ok(Some((kind, _))) => {
                    log(&format!("the board sent a frame of unknown type {kind}"))
                }
                Ok(None) => return,
                Err(error) => {
                    log(&format!("the board's stream failed: {error}"));
                    return;
                }
            }
        }
    });
    StreamRadio {
        connections: accepted,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_frame_is_its_length_its_type_and_its_body() {
        let (mut near, mut far) = tokio::io::duplex(64);
        write_frame(&mut near, FLAG_SET_CHUNK, &[9, 8])
            .await
            .unwrap();
        let mut bytes = [0u8; 5];
        far.read_exact(&mut bytes).await.unwrap();
        assert_eq!(bytes, [0, 3, 129, 9, 8]);
        assert_eq!(
            read_frame(&mut &bytes[..]).await.unwrap(),
            Some((129, vec![9, 8]))
        );
    }

    #[tokio::test]
    async fn the_end_of_the_stream_is_no_frame() {
        assert_eq!(read_frame(&mut &[][..]).await.unwrap(), None);
    }

    #[tokio::test]
    async fn a_body_past_the_frame_size_is_refused() {
        let (mut near, _far) = tokio::io::duplex(64);
        let body = vec![0u8; 65535];
        assert!(write_frame(&mut near, CONTROL, &body).await.is_err());
    }

    #[tokio::test]
    async fn a_connected_device_reports_and_is_written_to_through_the_board() {
        let (host, board) = tokio::io::duplex(1024);
        let (host_read, host_write) = tokio::io::split(host);
        let (mut board_read, mut board_write) = tokio::io::split(board);
        let mut radio = stream_radio(host_read, host_write, 100, Duration::from_millis(500));

        let mut connected = vec![0, 4, 7];
        connected.extend_from_slice(b"dev-1");
        write_frame(&mut board_write, CONNECTED, &connected)
            .await
            .unwrap();
        let mut device = radio.accept().await.unwrap().unwrap();
        assert_eq!(device.device_id().await.unwrap(), "dev-1");

        for chunk in chunks(&[1, 2, 3, 4, 5], 4) {
            write_frame(&mut board_write, REPORT_CHUNK, &chunk)
                .await
                .unwrap();
        }
        assert_eq!(
            device.next_report().await.unwrap(),
            Some(vec![1, 2, 3, 4, 5])
        );

        // The board answers each write before the host sends the next.
        let board = tokio::spawn(async move {
            let mut seen = Vec::new();
            for _ in 0..3 {
                seen.push(read_frame(&mut board_read).await.unwrap().unwrap());
                write_frame(&mut board_write, DONE, &[]).await.unwrap();
            }
            seen.push(read_frame(&mut board_read).await.unwrap().unwrap());
            write_frame(&mut board_write, DISCONNECTED, &[])
                .await
                .unwrap();
            seen
        });
        device.write_flag_set(&[6, 7, 8, 9, 10]).await.unwrap();
        device.control(Control::Delivered).await.unwrap();
        device.disconnect().await;
        assert_eq!(
            board.await.unwrap(),
            vec![
                (FLAG_SET_CHUNK, vec![7, 0b01, 6, 7, 8, 9]),
                (FLAG_SET_CHUNK, vec![7, 0b10, 10]),
                (CONTROL, vec![7, 1]),
                (DISCONNECT, vec![7]),
            ]
        );
        assert_eq!(device.next_report().await.unwrap(), None);
    }

    /// A connected device on a board whose frames the test plays by hand.
    async fn connected() -> (
        StreamPeripheral,
        tokio::io::ReadHalf<tokio::io::DuplexStream>,
        tokio::io::WriteHalf<tokio::io::DuplexStream>,
    ) {
        let (host, board) = tokio::io::duplex(1024);
        let (host_read, host_write) = tokio::io::split(host);
        let (board_read, mut board_write) = tokio::io::split(board);
        let mut radio = stream_radio(host_read, host_write, 100, Duration::from_millis(200));
        write_frame(&mut board_write, CONNECTED, &[0, 4, 0, b'd'])
            .await
            .unwrap();
        (
            radio.accept().await.unwrap().unwrap(),
            board_read,
            board_write,
        )
    }

    #[tokio::test]
    async fn a_write_the_board_says_failed_is_an_error() {
        let (mut device, mut board_read, mut board_write) = connected().await;
        let board = tokio::spawn(async move {
            read_frame(&mut board_read).await.unwrap();
            write_frame(&mut board_write, FAILED, &[]).await.unwrap();
            (board_read, board_write)
        });
        let error = device.control(Control::Contact).await.unwrap_err();
        assert_eq!(error.0, "the device refused the write");
        let _ = board.await;
    }

    #[tokio::test]
    async fn a_write_the_board_never_answers_times_out() {
        let (mut device, _board_read, _board_write) = connected().await;
        let error = device.control(Control::Contact).await.unwrap_err();
        assert_eq!(error.0, "the board did not answer the write in time");
    }

    #[tokio::test]
    async fn a_write_after_the_device_disconnected_is_an_error() {
        let (mut device, _board_read, mut board_write) = connected().await;
        write_frame(&mut board_write, DISCONNECTED, &[])
            .await
            .unwrap();
        assert_eq!(device.next_report().await.unwrap(), None);
        let error = device.control(Control::Contact).await.unwrap_err();
        assert_eq!(error.0, "the device has gone");
    }

    #[tokio::test]
    async fn the_radio_ends_with_the_stream() {
        let (host, board) = tokio::io::duplex(64);
        let (host_read, host_write) = tokio::io::split(host);
        let mut radio = stream_radio(host_read, host_write, 100, Duration::from_millis(500));
        drop(board);
        assert!(radio.accept().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn a_connected_frame_that_cannot_be_read_connects_nothing() {
        let (host, board) = tokio::io::duplex(1024);
        let (host_read, host_write) = tokio::io::split(host);
        let (_board_read, mut board_write) = tokio::io::split(board);
        let mut radio = stream_radio(host_read, host_write, 100, Duration::from_millis(500));
        write_frame(&mut board_write, CONNECTED, &[0, 4])
            .await
            .unwrap();
        write_frame(&mut board_write, CONNECTED, &[0, 0, 0, b'x'])
            .await
            .unwrap();
        write_frame(&mut board_write, CONNECTED, &[0, 4, 0, 0xff])
            .await
            .unwrap();
        write_frame(&mut board_write, CONNECTED, &[0, 4, 0, b'y'])
            .await
            .unwrap();
        let mut device = radio.accept().await.unwrap().unwrap();
        assert_eq!(device.device_id().await.unwrap(), "y");
    }
}
