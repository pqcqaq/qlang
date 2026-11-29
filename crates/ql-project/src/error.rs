//! Public error types of the project layer and their human-readable rendering.

use std::fmt;
use std::path::PathBuf;

use crate::paths::display_path;

#[derive(Debug)]
pub enum ProjectError {
    ManifestNotFound {
        start: PathBuf,
    },
    PackageNotDefined {
        path: PathBuf,
    },
    PackageSourceRootNotFound {
        path: PathBuf,
    },
    Read {
        path: PathBuf,
        error: std::io::Error,
    },
    Parse {
        path: PathBuf,
        message: String,
    },
}

#[derive(Debug)]
pub enum InterfaceError {
    Read {
        path: PathBuf,
        error: std::io::Error,
    },
    Parse {
        path: PathBuf,
        message: String,
    },
}

impl fmt::Display for ProjectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ManifestNotFound { start } => write!(
                f,
                "could not find `qlang.toml` starting from `{}`",
                display_path(start)
            ),
            Self::PackageNotDefined { path } => write!(
                f,
                "manifest `{}` does not declare `[package].name`",
                display_path(path)
            ),
            Self::PackageSourceRootNotFound { path } => write!(
                f,
                "package source directory `{}` does not exist",
                display_path(path)
            ),
            Self::Read { path, error } => write!(
                f,
                "failed to read manifest `{}`: {error}",
                display_path(path)
            ),
            Self::Parse { path, message } => {
                write!(f, "invalid manifest `{}`: {message}", display_path(path))
            }
        }
    }
}

impl fmt::Display for InterfaceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, error } => write!(
                f,
                "failed to read interface `{}`: {error}",
                display_path(path)
            ),
            Self::Parse { path, message } => {
                write!(f, "invalid interface `{}`: {message}", display_path(path))
            }
        }
    }
}
