//! utility modules for the hft system
//!
//! contains shared functionality used across the codebase:
//! - decimal type aliases and financial calculations
//! - error types and result aliases

pub mod decimal;
pub mod error;

pub use decimal::{Fee, Price, Quantity};
pub use error::{HftError, Result};
