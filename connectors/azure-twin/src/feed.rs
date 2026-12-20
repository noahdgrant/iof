//! The change feed: the twin change events IoT Hub routes to an endpoint, in order within
//! each partition (design/azure-twin.md, The connector). Event Hubs is the real one
//! (`event_hubs`), and the stand-in's is for tests (`stand_in`).

use std::collections::BTreeMap;
use std::future::Future;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

/// One event of the feed: its application properties as text, its body, and where it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub properties: BTreeMap<String, String>,
    pub body: Vec<u8>,
    pub position: Position,
}

/// Where an event is: its partition and its sequence number there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    pub partition: String,
    pub sequence: i64,
}

/// A source of twin change events.
pub trait ChangeFeed: Send + 'static {
    /// Waits for the next event. An error is one the feed may get over, such as a lost
    /// connection: the connector logs it and asks again after a wait.
    fn next(&mut self) -> impl Future<Output = Result<Event, String>> + Send;

    /// Records that the connector has the event at `position`, so that a restart starts
    /// after it.
    fn handled(&mut self, position: &Position) -> impl Future<Output = Result<(), String>> + Send;
}

/// The checkpoint file: the sequence number of the last event the connector took from each
/// partition, `{"partitions":{"0":41,"1":7}}`. It is written whole to a file beside it,
/// flushed to the disk, and renamed over it, and the folder is flushed after, so a crash or
/// a power cut leaves the old one or the new one, never an empty one.
#[derive(Debug)]
pub struct Checkpoint {
    path: PathBuf,
    partitions: BTreeMap<String, i64>,
}

impl Checkpoint {
    /// Reads the file at `path`, or starts with nothing when there is none. A file that is
    /// there and cannot be read is an error, so a restart never starts over unseen.
    pub fn load(path: &Path) -> Result<Checkpoint, String> {
        let partitions = match std::fs::read(path) {
            Ok(bytes) => parse(&bytes).ok_or_else(|| {
                format!(
                    "the checkpoint file {} is not one: {{\"partitions\":{{\"<partition>\":<sequence number>}}}}",
                    path.display()
                )
            })?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => {
                return Err(format!(
                    "cannot read the checkpoint file {}: {error}",
                    path.display()
                ));
            }
        };
        Ok(Checkpoint {
            path: path.to_owned(),
            partitions,
        })
    }

    /// The sequence number of the last event taken from `partition`.
    pub fn last(&self, partition: &str) -> Option<i64> {
        self.partitions.get(partition).copied()
    }

    /// Records `position` and writes the file.
    pub fn record(&mut self, position: &Position) -> Result<(), String> {
        self.partitions
            .insert(position.partition.clone(), position.sequence);
        let text = json!({"partitions": self.partitions}).to_string();
        let mut temporary = self.path.clone().into_os_string();
        temporary.push(".new");
        let temporary = PathBuf::from(temporary);
        write_durably(&temporary, &self.path, text.as_bytes()).map_err(|error| {
            format!(
                "cannot write the checkpoint file {}: {error}",
                self.path.display()
            )
        })
    }
}

/// Writes `bytes` to `temporary`, flushed to the disk, renames it over `path`, and flushes
/// the folder that holds both, so the rename outlives a power cut too. A platform that
/// cannot flush a folder keeps the rename as its file system orders it.
fn write_durably(temporary: &Path, path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut file = std::fs::File::create(temporary)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(temporary, path)?;
    let folder = match path.parent() {
        Some(folder) if !folder.as_os_str().is_empty() => folder,
        _ => Path::new("."),
    };
    if let Ok(folder) = std::fs::File::open(folder) {
        let _ = folder.sync_all();
    }
    Ok(())
}

fn parse(bytes: &[u8]) -> Option<BTreeMap<String, i64>> {
    let document: Value = serde_json::from_slice(bytes).ok()?;
    document
        .get("partitions")?
        .as_object()?
        .iter()
        .map(|(partition, sequence)| Some((partition.clone(), sequence.as_i64()?)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "iof-azure-twin-checkpoint-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn position(partition: &str, sequence: i64) -> Position {
        Position {
            partition: partition.to_owned(),
            sequence,
        }
    }

    #[test]
    fn no_file_is_no_checkpoint() {
        let dir = folder("none");
        let checkpoint = Checkpoint::load(&dir.join("checkpoint.json")).unwrap();
        assert_eq!(checkpoint.last("0"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_recorded_position_is_there_after_a_restart() {
        let dir = folder("record");
        let path = dir.join("checkpoint.json");
        let mut checkpoint = Checkpoint::load(&path).unwrap();
        checkpoint.record(&position("0", 41)).unwrap();
        checkpoint.record(&position("1", 7)).unwrap();
        checkpoint.record(&position("0", 42)).unwrap();
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            r#"{"partitions":{"0":42,"1":7}}"#
        );
        let again = Checkpoint::load(&path).unwrap();
        assert_eq!(again.last("0"), Some(42));
        assert_eq!(again.last("1"), Some(7));
        assert_eq!(again.last("2"), None);
        assert!(!dir.join("checkpoint.json.new").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_is_not_a_checkpoint_is_refused() {
        let dir = folder("bad");
        let path = dir.join("checkpoint.json");
        for text in ["", "{", r#"{"partitions":{"0":"x"}}"#, r#"{"other":{}}"#] {
            std::fs::write(&path, text).unwrap();
            assert_eq!(
                Checkpoint::load(&path).unwrap_err(),
                format!(
                    "the checkpoint file {} is not one: {{\"partitions\":{{\"<partition>\":<sequence number>}}}}",
                    path.display()
                ),
                "{text:?}"
            );
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_checkpoint_that_cannot_be_written_says_where() {
        let dir = folder("unwritable");
        let path = dir.join("missing").join("checkpoint.json");
        let mut checkpoint = Checkpoint::load(&path).unwrap();
        assert!(
            checkpoint
                .record(&position("0", 1))
                .unwrap_err()
                .starts_with(&format!(
                    "cannot write the checkpoint file {}",
                    path.display()
                ))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
