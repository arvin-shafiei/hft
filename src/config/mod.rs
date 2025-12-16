//! configuration management module
//!
//! handles loading config from multiple sources:
//! 1. default config file (`config/default.toml`)
//! 2. environment-specific overrides (`config/{env}.toml`)
//! 3. environment variables
//!
//! environment variables take precedence over file config

mod settings;

pub use settings::*;
