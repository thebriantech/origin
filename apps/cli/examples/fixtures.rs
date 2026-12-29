use anyhow::{Context, Result};
use std::path::PathBuf;

mod corpus;

fn main() -> Result<()> {
    let root = std::env::args_os()
        .nth(1)
        .context("pass a new directory for the smoke corpus")?;
    corpus::generate(&PathBuf::from(root))
}
