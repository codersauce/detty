//! The conversation with the terminal on Windows. It isn't built yet, and says so.

use std::{io, time::Duration};

use crate::probe::Probe;

/// Has no values, so nothing can be asked by accident.
#[derive(Debug)]
pub(crate) enum Tty {}

impl Tty {
    pub(crate) const fn open() -> Result<Self, &'static str> {
        Err(crate::probe::NO_WINDOWS_CONSOLE)
    }

    pub(crate) const fn converse(
        &self,
        _probe: &mut Probe,
        _limit: Duration,
        _typed: &mut Vec<u8>,
    ) -> io::Result<()> {
        match *self {}
    }
}
