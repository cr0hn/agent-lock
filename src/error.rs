//! Error type shared by the library.

use std::path::PathBuf;

/// Every failure the library can report. All of them map to exit code 2 in the CLI.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A file could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// Path involved in the failed operation.
        path: PathBuf,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// A manifest or lockfile is not valid JSON or does not match its contract.
    #[error("{origin}: {message}")]
    Parse {
        /// Where the document came from (a path or `<stdin>`).
        origin: String,
        /// Human readable description, including the JSON path when known.
        message: String,
    },
    /// The document parsed but breaks a rule of the contract.
    #[error("{origin}: {message}")]
    Invalid {
        /// Where the document came from.
        origin: String,
        /// What rule was broken.
        message: String,
    },
}

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }

    /// Builds an [`Error::Invalid`].
    pub fn invalid(origin: impl Into<String>, message: impl Into<String>) -> Self {
        Self::Invalid {
            origin: origin.into(),
            message: message.into(),
        }
    }
}

/// Library result alias.
pub type Result<T, E = Error> = std::result::Result<T, E>;
