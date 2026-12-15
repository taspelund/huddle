//! VHDL front end (in progress).

use crate::config::Config;
use crate::{Error, Formatted};

pub fn format(src: &str, _cfg: &Config) -> Result<Formatted, Error> {
    Ok(Formatted { text: src.to_string(), warnings: vec!["VHDL is not supported yet; file kept as written".into()] })
}
