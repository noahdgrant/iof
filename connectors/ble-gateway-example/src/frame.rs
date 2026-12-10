//! Chunks and control opcodes of the IoF GATT service, as "Chunks" and "Control opcodes" in
//! design/ble/v1.md define them.

const FIRST: u8 = 0b01;
const LAST: u8 = 0b10;

/// What a gateway writes to the Control characteristic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// IoF took the last report with 200.
    Delivered = 1,
    /// IoF refused the last report with 400.
    Refused = 2,
    /// IoF answered with nothing to deliver, to a check-in with no report.
    Contact = 3,
}

impl Control {
    pub fn from_byte(byte: u8) -> Option<Control> {
        match byte {
            1 => Some(Control::Delivered),
            2 => Some(Control::Refused),
            3 => Some(Control::Contact),
            _ => None,
        }
    }
}

/// How many bytes of message one chunk carries when a write carries at most `mtu` bytes
/// including the 3 bytes of the ATT header, and one byte of the chunk is its flags: `mtu`
/// less 4, and at least 1.
pub fn payload_for_mtu(mtu: usize) -> usize {
    mtu.saturating_sub(4).max(1)
}

/// Cuts `message` into chunks of at most `payload` bytes of message each, so that each
/// chunk is at most `payload + 1` bytes. A message of no bytes is one chunk of the flags
/// byte alone.
pub fn chunks(message: &[u8], payload: usize) -> Vec<Vec<u8>> {
    assert!(payload > 0, "a chunk must carry at least one byte");
    let pieces: Vec<&[u8]> = if message.is_empty() {
        vec![message]
    } else {
        message.chunks(payload).collect()
    };
    let last = pieces.len() - 1;
    pieces
        .iter()
        .enumerate()
        .map(|(index, piece)| {
            let mut chunk =
                vec![if index == 0 { FIRST } else { 0 } | if index == last { LAST } else { 0 }];
            chunk.extend_from_slice(piece);
            chunk
        })
        .collect()
}

/// Why a chunk was dropped, with the message it belonged to.
#[derive(Debug, PartialEq, Eq)]
pub enum Dropped {
    /// The chunk was empty, or set a flag bit this version does not define.
    Malformed,
    /// A chunk came that was neither first nor followed a chunk of a message.
    Orphan,
    /// The message grew past the limit.
    TooLong,
}

/// Puts chunks back into messages.
pub struct Reassembler {
    limit: usize,
    /// The message so far, when a first chunk has come and its last has not.
    partial: Option<Vec<u8>>,
}

impl Reassembler {
    /// A reader that drops a message longer than `limit` bytes.
    pub fn new(limit: usize) -> Reassembler {
        Reassembler {
            limit,
            partial: None,
        }
    }

    /// Takes the next chunk: `Ok(Some(message))` when it ended a message, `Ok(None)` when
    /// the message goes on, and an error when the chunk and its message are dropped.
    pub fn push(&mut self, chunk: &[u8]) -> Result<Option<Vec<u8>>, Dropped> {
        let Some((&flags, piece)) = chunk.split_first() else {
            self.partial = None;
            return Err(Dropped::Malformed);
        };
        if flags & !(FIRST | LAST) != 0 {
            self.partial = None;
            return Err(Dropped::Malformed);
        }
        if flags & FIRST != 0 {
            self.partial = Some(Vec::new());
        }
        let Some(message) = self.partial.as_mut() else {
            return Err(Dropped::Orphan);
        };
        if message.len() + piece.len() > self.limit {
            self.partial = None;
            return Err(Dropped::TooLong);
        }
        message.extend_from_slice(piece);
        if flags & LAST != 0 {
            return Ok(self.partial.take());
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reassemble(chunks: &[Vec<u8>], limit: usize) -> Vec<Result<Option<Vec<u8>>, Dropped>> {
        let mut reassembler = Reassembler::new(limit);
        chunks.iter().map(|chunk| reassembler.push(chunk)).collect()
    }

    #[test]
    fn a_chunk_fits_one_write_of_the_mtu() {
        assert_eq!(payload_for_mtu(23), 19);
        assert_eq!(payload_for_mtu(247), 243);
        assert_eq!(payload_for_mtu(4), 1);
        assert_eq!(payload_for_mtu(0), 1);
    }

    #[test]
    fn a_message_of_one_chunk_has_both_bits() {
        assert_eq!(chunks(&[7, 8], 5), vec![vec![0b11, 7, 8]]);
    }

    #[test]
    fn a_long_message_is_first_then_middle_then_last() {
        assert_eq!(
            chunks(&[1, 2, 3, 4, 5], 2),
            vec![vec![0b01, 1, 2], vec![0b00, 3, 4], vec![0b10, 5]]
        );
    }

    #[test]
    fn an_empty_message_is_the_flags_byte_alone() {
        assert_eq!(chunks(&[], 5), vec![vec![0b11]]);
    }

    #[test]
    fn chunks_come_back_as_the_message() {
        let message: Vec<u8> = (0..=255).collect();
        let results = reassemble(&chunks(&message, 20), 1000);
        assert_eq!(results.last().unwrap(), &Ok(Some(message)));
        assert!(results[..results.len() - 1].iter().all(|r| r == &Ok(None)));
    }

    #[test]
    fn an_empty_message_comes_back_empty() {
        assert_eq!(reassemble(&chunks(&[], 5), 10), vec![Ok(Some(vec![]))]);
    }

    #[test]
    fn a_chunk_that_neither_starts_nor_follows_one_is_an_orphan() {
        assert_eq!(reassemble(&[vec![0b10, 1]], 10), vec![Err(Dropped::Orphan)]);
    }

    #[test]
    fn a_chunk_after_a_last_chunk_is_an_orphan() {
        assert_eq!(
            reassemble(&[vec![0b11, 1], vec![0b10, 2]], 10),
            vec![Ok(Some(vec![1])), Err(Dropped::Orphan)]
        );
    }

    #[test]
    fn a_first_chunk_drops_the_partial_message_before_it() {
        assert_eq!(
            reassemble(&[vec![0b01, 1], vec![0b11, 9]], 10),
            vec![Ok(None), Ok(Some(vec![9]))]
        );
    }

    #[test]
    fn a_flag_bit_this_version_does_not_define_drops_the_message() {
        assert_eq!(
            reassemble(&[vec![0b01, 1], vec![0b100, 2], vec![0b10, 3]], 10),
            vec![Ok(None), Err(Dropped::Malformed), Err(Dropped::Orphan)]
        );
    }

    #[test]
    fn a_chunk_with_no_flags_byte_is_malformed() {
        assert_eq!(reassemble(&[vec![]], 10), vec![Err(Dropped::Malformed)]);
    }

    #[test]
    fn a_message_past_the_limit_is_dropped_whole() {
        assert_eq!(
            reassemble(&[vec![0b01, 1, 2], vec![0b00, 3], vec![0b10, 4]], 3),
            vec![Ok(None), Ok(None), Err(Dropped::TooLong)]
        );
    }

    #[test]
    fn a_message_of_exactly_the_limit_comes_through() {
        assert_eq!(
            reassemble(&[vec![0b11, 1, 2, 3]], 3),
            vec![Ok(Some(vec![1, 2, 3]))]
        );
    }

    #[test]
    fn control_opcodes_are_one_to_three() {
        assert_eq!(Control::from_byte(1), Some(Control::Delivered));
        assert_eq!(Control::from_byte(2), Some(Control::Refused));
        assert_eq!(Control::from_byte(3), Some(Control::Contact));
        assert_eq!(Control::from_byte(0), None);
        assert_eq!(Control::from_byte(4), None);
    }
}
