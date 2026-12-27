use dasta_excel_inspector::{Finding::*, InspectError, inspect};
use rust_xlsxwriter::Workbook;

#[test]
fn same_customer_view_different_export() {
    for (include, hide) in [(false, false), (true, false), (true, true)] {
        let mut book = Workbook::new();
        let sheet = book.add_worksheet();
        sheet.set_name("PRIVATE-SHEET").unwrap();
        sheet
            .write(0, 0, "Artikel")
            .unwrap()
            .write(0, 1, "EUR")
            .unwrap();
        sheet
            .write(1, 0, "RING-100")
            .unwrap()
            .write(1, 1, 24)
            .unwrap();
        sheet
            .write(2, 0, "CAP-200")
            .unwrap()
            .write(2, 1, 12)
            .unwrap();
        if include {
            sheet
                .write(0, 2, "PRIVATE-DATA")
                .unwrap()
                .write(1, 2, 11)
                .unwrap();
        }
        if hide {
            sheet.set_column_hidden(2).unwrap();
        }
        let bytes = book.save_to_buffer().unwrap();
        let result = inspect(&bytes).unwrap();
        if hide {
            assert_eq!(
                result,
                [HiddenColumns {
                    sheet: 1,
                    first: 3,
                    last: 3
                }]
            );
        } else {
            assert!(result.is_empty());
        }
        assert!(!format!("{result:?}").contains("PRIVATE"));
        for len in [0, 1, bytes.len() / 2, bytes.len() - 1] {
            assert!(inspect(&bytes[..len]).is_err());
        }
    }
}

#[test]
fn nested_findings_and_maximum_coordinates() {
    let mut book = Workbook::new();
    book.add_worksheet();
    let hidden = book.add_worksheet();
    hidden.set_hidden(true);
    hidden.set_column_hidden(16_383).unwrap();
    hidden.write(1_048_575, 0, 42).unwrap();
    hidden.set_row_hidden(1_048_575).unwrap();
    book.add_worksheet().set_very_hidden(true);
    assert_eq!(
        inspect(&book.save_to_buffer().unwrap()).unwrap(),
        [
            HiddenSheet {
                sheet: 2,
                very_hidden: false
            },
            HiddenColumns {
                sheet: 2,
                first: 16_384,
                last: 16_384
            },
            HiddenRow {
                sheet: 2,
                row: 1_048_576
            },
            HiddenSheet {
                sheet: 3,
                very_hidden: true
            },
        ]
    );
}

#[test]
fn input_limit_before_reading() {
    assert_eq!(
        inspect(&vec![0; 8 * 1024 * 1024 + 1]),
        Err(InspectError::LimitExceeded)
    );
    assert!(inspect(b"not an Excel file").is_err());
}
