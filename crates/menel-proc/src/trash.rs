//! Sending files to the system trash (the Recycle Bin on Windows), where they can be recovered.

use std::io;
use std::path::Path;

/// Moves `path` to the system trash. Blocks on the file system. Where the system has no trash for
/// `path` it fails and leaves the file in place.
pub fn move_to_trash(path: &Path) -> io::Result<()> {
    ::trash::delete(path).map_err(|e| match e {
        ::trash::Error::Os { description, .. } | ::trash::Error::Unknown { description } => {
            io::Error::other(description)
        }
        other => io::Error::other(other),
    })
}
