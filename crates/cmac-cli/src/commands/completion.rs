//! `cmac completion <shell>`.

use anyhow::Result;
use clap::CommandFactory;
use clap_complete::Shell;
use std::io::{ErrorKind, Write};

use crate::cli::Cli;

pub fn run_completion(shell: Shell) -> Result<()> {
    // Built in memory first: `generate` panics if the reader goes away (`| head`).
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut Cli::command(), "cmac", &mut script);
    match std::io::stdout().write_all(&script) {
        Err(e) if e.kind() != ErrorKind::BrokenPipe => Err(e.into()),
        _ => Ok(()),
    }
}
