use dasta_excel_inspector::{Finding::*, InspectError, inspect};
use rust_xlsxwriter::Workbook;
use std::io::{Cursor, Read, Write};
use std::sync::OnceLock;
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

const BOOK: &str = "xl/workbook.xml";
const REL: &str = "xl/_rels/workbook.xml.rels";
const WS: &str = "xl/worksheets/sheet1.xml";
const WS2: &str = "xl/worksheets/sheet2.xml";
const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

fn fixture() -> &'static [(String, String)] {
    static FILES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    FILES.get_or_init(|| {
        let mut book = Workbook::new();
        book.add_worksheet().write(0, 0, "A").unwrap();
        book.add_worksheet().write(0, 0, "B").unwrap();
        let mut zip = ZipArchive::new(Cursor::new(book.save_to_buffer().unwrap())).unwrap();
        (0..zip.len())
            .map(|i| {
                let mut f = zip.by_index(i).unwrap();
                let mut s = String::new();
                f.read_to_string(&mut s).unwrap();
                (f.name().unwrap().into_owned(), s)
            })
            .collect()
    })
}

fn edit(part: &str, replace: impl Fn(&str) -> String) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let mut changed = false;
    for (name, data) in fixture() {
        let text = if name == part {
            changed = true;
            replace(data)
        } else {
            data.clone()
        };
        if text.is_empty() {
            continue;
        }
        zip.start_file(name.as_str(), SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    assert!(changed);
    zip.finish().unwrap().into_inner()
}

fn worksheet(body: &str) -> Vec<u8> {
    edit(WS, |_| {
        format!(r#"<worksheet xmlns="{NS}">{body}</worksheet>"#)
    })
}

#[test]
fn ranges_and_boolean_forms() {
    let b = worksheet(
        r#"<cols><col min="1" max="2" hidden="false"/><col min="3" max="17" hidden="true"/></cols><sheetData><row r="2" hidden="0"/><row r="5" hidden="1"/></sheetData>"#,
    );
    assert_eq!(
        inspect(&b).unwrap(),
        [
            HiddenColumns {
                sheet: 1,
                first: 3,
                last: 17
            },
            HiddenRow { sheet: 1, row: 5 }
        ]
    );
}

#[test]
fn prefixed_names_and_absolute_relationship() {
    let b = edit(WS, |_| {
        format!(
            r#"<x:worksheet xmlns:x="{NS}"><x:sheetData><x:row r="73" hidden="true"/></x:sheetData></x:worksheet>"#
        )
    });
    assert_eq!(inspect(&b).unwrap(), [HiddenRow { sheet: 1, row: 73 }]);
    let b = edit(REL, |s| {
        s.replace("Target=\"worksheets/", "Target=\"/xl/worksheets/")
    });
    assert!(inspect(&b).unwrap().is_empty());
}

#[test]
fn sheet_numbers_use_tab_order() {
    let b = edit(BOOK, |s| {
        s.replace(r#"sheetId="2""#, r#"sheetId="81" state="veryHidden""#)
    });
    assert_eq!(
        inspect(&b).unwrap(),
        [HiddenSheet {
            sheet: 2,
            very_hidden: true
        }]
    );
}

#[test]
fn broken_relationships_are_errors() {
    for replacement in [
        "../sheet1.xml",
        "sheet2.xml",
        "missing.xml",
        "https://example.org",
    ] {
        let b = edit(REL, |s| s.replace("sheet1.xml", replacement));
        assert!(inspect(&b).is_err());
    }
    for (part, from, to) in [
        (REL, "Id=\"rId2\"", "Id=\"rId1\""),
        (REL, "Target=", "TargetMode=\"External\" Target="),
        (BOOK, "sheetId=\"2\"", "sheetId=\"1\""),
        (BOOK, "r:id=\"rId2\"", "r:id=\"rId1\""),
        (BOOK, "sheetId=\"2\"", "sheetId=\"2\" state=\"maybe\""),
        ("_rels/.rels", "xl/workbook.xml", "xl/other.xml"),
        (
            "[Content_Types].xml",
            "spreadsheetml.sheet.main+xml",
            "macroEnabled.main+xml",
        ),
    ] {
        let b = edit(part, |s| {
            assert!(s.contains(from));
            s.replace(from, to)
        });
        assert!(inspect(&b).is_err(), "{from}");
    }
}

#[test]
fn missing_and_malformed_parts() {
    for part in ["[Content_Types].xml", "_rels/.rels", REL, BOOK, WS, WS2] {
        assert!(inspect(&edit(part, |_| String::new())).is_err());
        let err = inspect(&edit(part, |_| "<PRIVATE".into())).unwrap_err();
        assert!(!format!("{err:?} {err}").contains("PRIVATE"));
    }
}

#[test]
fn invalid_visibility_data_never_returns_a_clean_result() {
    for body in [
        "",
        "<sheetData/><sheetData/>",
        "<sheetData><row hidden='1'/></sheetData>",
        "<sheetData><row r='0'/></sheetData>",
        "<sheetData><row r='1048577'/></sheetData>",
        "<sheetData><row r='1' hidden='yes'/></sheetData>",
        "<sheetData><row r='1'/><row r='1'/></sheetData>",
        "<sheetData/><row r='7' hidden='1'/>",
        "<cols><col min='3' max='2'/></cols><sheetData/>",
        "<cols><col min='1' max='16385'/></cols><sheetData/>",
        "<cols><col min='1' hidden='1'/></cols><sheetData/>",
        "<cols><col min='1' max='2' hidden='unknown'/></cols><sheetData/>",
        "<sheetFormatPr zeroHeight='true'/><sheetData/>",
        "<AlternateContent xmlns='urn:ignored'/><sheetData/>",
        "<sheetData><row xmlns='urn:wrong' r='8' hidden='1'/></sheetData>",
    ] {
        assert!(inspect(&worksheet(body)).is_err(), "{body}");
    }
}

#[test]
fn unsupported_xml() {
    for s in [
        "<!DOCTYPE worksheet><worksheet/>",
        "<worksheet><sheetData/></worksheet>",
        "<chartsheet/>",
    ] {
        assert!(inspect(&edit(WS, |_| s.into())).is_err());
    }
}

#[test]
fn bounded_report() {
    let rows: String = (1..=10_001)
        .map(|r| format!("<row r='{r}' hidden='1'/>"))
        .collect();
    let bytes = worksheet(&format!("<sheetData>{rows}</sheetData>"));
    assert_eq!(inspect(&bytes), Err(InspectError::LimitExceeded));
}

#[test]
fn extension_attributes_do_not_shadow_ooxml() {
    let b = worksheet(
        r#"<cols><col xmlns:x="urn:other" x:min="7" min="3" max="3" x:hidden="0" hidden="1"/></cols>
        <sheetData xmlns:x="urn:other"><row x:r="23" r="1" x:hidden="0" hidden="true"/>
        <row r="2" x:hidden="1"/></sheetData>"#,
    );
    assert_eq!(
        inspect(&b).unwrap(),
        [
            HiddenColumns {
                sheet: 1,
                first: 3,
                last: 3
            },
            HiddenRow { sheet: 1, row: 1 }
        ]
    );
    let b = edit(BOOK, |s| {
        s.replace(
            r#"sheetId="2""#,
            r#"sheetId="2" xmlns:x="urn:other" x:state="visible" state="veryHidden""#,
        )
    });
    assert_eq!(
        inspect(&b).unwrap(),
        [HiddenSheet {
            sheet: 2,
            very_hidden: true
        }]
    );
    let b = worksheet(
        "<sheetFormatPr xmlns:x='urn:other' x:zeroHeight='0' zeroHeight='1'/><sheetData/>",
    );
    assert_eq!(inspect(&b), Err(InspectError::Unsupported));
}

#[test]
fn rejects_wrong_encoding_and_misplaced_hiding_flags() {
    let b = edit(WS, |_| {
        format!(
            r#"<?xml version="1.0" encoding = 'UTF-16'?><worksheet xmlns="{NS}"><sheetData/></worksheet>"#
        )
    });
    assert_eq!(inspect(&b), Err(InspectError::Unsupported));
    for body in [
        "<sheetData><rw r='1' hidden='1'/></sheetData>",
        "<cols><wrong/></cols><sheetData/>",
        "<sheetData hidden='1'/>",
    ] {
        assert!(inspect(&worksheet(body)).is_err());
    }
}
