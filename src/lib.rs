//! Check a complete XLSX buffer before starting a download.
//!
//! The input is a small, trusted, application-generated workbook. The report
//! contains positions, never sheet names or cell values. No network or disk I/O.
//!
//! ```
//! use dasta_excel_inspector::{inspect, Finding};
//! use rust_xlsxwriter::Workbook;
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let mut book = Workbook::new();
//! let sheet = book.add_worksheet();
//! sheet.write(0, 2, "internal")?.set_column_hidden(2)?;
//! let bytes = book.save_to_buffer()?;
//! assert_eq!(inspect(&bytes)?, vec![
//!     Finding::HiddenColumns { sheet: 1, first: 3, last: 3 },
//! ]);
//! # Ok(()) }
//! ```
//!
//! Check the report **and** the error path. A workbook without explicit hiding
//! may still contain private data. Check allowed fields separately. See the
//! [example and supported profile](https://www.dasta-gmbh.de/en/insights/excel-inspector-rust/).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod package;
mod sheets;

use std::fmt;

/// One explicit hiding instruction. All numbers are one-based.
/// Sheet numbers follow the workbook tab order, including hidden sheets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Finding {
    /// A worksheet with state hidden or veryHidden.
    HiddenSheet {
        /// Position in the workbook.
        sheet: u32,
        /// True for the veryHidden state.
        very_hidden: bool,
    },
    /// A single row with hidden set.
    HiddenRow {
        /// Position of the sheet.
        sheet: u32,
        /// Excel row number.
        row: u32,
    },
    /// An inclusive column range from a single column definition.
    HiddenColumns {
        /// Position of the sheet.
        sheet: u32,
        /// First column, with A = 1.
        first: u32,
        /// Last column, inclusive.
        last: u32,
    },
}

/// No partial report is returned on failure.
#[derive(Debug, Clone, Copy, Eq, PartialEq)]
#[non_exhaustive]
pub enum InspectError {
    /// Unreadable ZIP data or inconsistent package structure.
    InvalidPackage,
    /// Unreadable XML, missing structure or invalid visibility metadata.
    InvalidXml,
    /// A feature outside the supported XLSX profile.
    Unsupported,
    /// A workbook exceeds an inspection limit.
    LimitExceeded,
}

impl fmt::Display for InspectError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidPackage => "invalid XLSX package",
            Self::InvalidXml => "invalid spreadsheet XML or visibility metadata",
            Self::Unsupported => "unsupported XLSX feature",
            Self::LimitExceeded => "XLSX inspection limit exceeded",
        })
    }
}
impl std::error::Error for InspectError {}

type Result<T> = std::result::Result<T, InspectError>;

/// Inspects an entire XLSX buffer without extracting files to disk.
///
/// Returns sheet states and explicit row and column hiding flags in workbook
/// order. An empty vector means no such flags were found. This does not inspect
/// comments, values, styles, formulas, drawings or the effect of filters.
/// Use before writing the first response byte. Do not use for untrusted uploads.
///
/// # Errors
///
/// Returns [`InspectError`] for broken package structure, unsupported workbook
/// layouts and exceeded limits. Supports ordinary OOXML Transitional worksheets
/// with explicit row numbers, UTF-8 XML and conventional internal part paths.
/// Limits include 8 MiB input, 32 MiB expanded total, 8 MiB per part, 512 ZIP
/// entries, 64 worksheets, 200,000 XML nodes per inspected part and 10,000
/// findings. The function does not validate the full OOXML schema.
pub fn inspect(bytes: &[u8]) -> Result<Vec<Finding>> {
    let parts = package::unpack(bytes)?;
    let sheets = package::workbook(&parts)?;
    let mut report = Vec::new();
    for (index, part) in sheets.iter().enumerate() {
        let sheet = (index + 1) as u32;
        if let Some(very_hidden) = part.hidden {
            sheets::record(&mut report, Finding::HiddenSheet { sheet, very_hidden })?;
        }
        sheets::scan(part.xml, sheet, &mut report)?;
    }
    Ok(report)
}
