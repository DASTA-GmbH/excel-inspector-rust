//! Run with: cargo run --locked --example price_list
use dasta_excel_inspector::{Finding, inspect};
use rust_xlsxwriter::{Workbook, XlsxError};

fn export(internal: bool, hide: bool) -> Result<Vec<u8>, XlsxError> {
    let mut book = Workbook::new();
    let sheet = book.add_worksheet();
    sheet.set_name("Angebot")?;
    sheet.write(0, 0, "Artikel")?.write(0, 1, "EUR")?;
    sheet.write(1, 0, "RING-100")?.write(1, 1, 24)?;
    sheet.write(2, 0, "CAP-200")?.write(2, 1, 12)?;
    if internal {
        sheet
            .write(0, 2, "Intern")?
            .write(1, 2, 11)?
            .write(2, 2, 6)?;
    }
    if hide {
        sheet.set_column_hidden(2)?; // The writer uses zero-based coordinates.
    }
    book.save_to_buffer()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let customer = export(false, false)?;
    let hidden = export(true, true)?;
    let visible = export(true, false)?;
    assert!(inspect(&customer)?.is_empty());
    let report = inspect(&hidden)?;
    assert_eq!(
        report,
        [Finding::HiddenColumns {
            sheet: 1,
            first: 3,
            last: 3
        }]
    );
    println!("Hold download: {report:?}");
    assert!(inspect(&visible)?.is_empty());
    println!("Visible internal data requires a separate field policy.");
    assert!(inspect(&hidden[..hidden.len() / 2]).is_err());
    println!("Incomplete workbook: hold download.");
    Ok(())
}
