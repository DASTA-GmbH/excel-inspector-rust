# DASTA Excel Inspector for Rust

A customer sees two prices in a spreadsheet. Is the internal cost column really
gone, or did the exporter just hide it? Check the complete XLSX buffer in your
Rust application **before writing the first response byte**. The report uses
one-based sheet, row and column positions. It contains no cell values, sheet
names or file paths. The library uses no temporary files or network requests.

[English guide](https://www.dasta-gmbh.de/en/insights/excel-inspector-rust/) ·
[Deutsche Anleitung](https://www.dasta-gmbh.de/wissen/excel-inspector-rust/)

## Try the example

Use Rust 1.89 or later. Run these commands from the source directory of v0.1.0.
The first build downloads dependencies. The example uses synthetic data.

```sh
cargo test --locked
cargo run --locked --example price_list
```

The example writes RING-100 at EUR 24 and CAP-200 at EUR 12 into memory with
`rust_xlsxwriter`. A second export has the same customer view and an internal
column C. Its single finding is
`HiddenColumns { sheet: 1, first: 3, last: 3 }`. A third export leaves that
internal column visible. It has no hiding flags, yet still needs a field check.

## Use it in an exporter

Once 0.1.0 is available on crates.io, add `dasta-excel-inspector = "=0.1.0"`
to the dependencies of your Cargo.toml. The writer is only needed to generate
the example and test inputs. You can pass bytes produced by your own exporter.

```rust
use dasta_excel_inspector::inspect;

enum NextStep {
    CheckAllowedFields,
    HoldDownload,
    InspectionIncomplete,
}

fn next_step(xlsx: &[u8]) -> NextStep {
    match inspect(xlsx) {
        Ok(findings) if findings.is_empty() => NextStep::CheckAllowedFields,
        Ok(_) => NextStep::HoldDownload,
        Err(_) => NextStep::InspectionIncomplete,
    }
}
```

Hold the download on errors too. Only send the same bytes after all your checks
have passed. A response that has already started streaming is too late to stop.

## Supported profile

This is a structural check for small, trusted, application-generated OOXML
Transitional workbooks. Use UTF-8 XML, conventional internal worksheet paths
under `xl/worksheets/` and explicit one-based row numbers in increasing order.
The inspector resolves the workbook relationships, checks visible, hidden and
veryHidden sheet states and reports row and column definitions marked hidden.
Column ranges are inclusive. Hidden worksheets are also inspected. The result
follows tab order and XML order within each sheet. Malformed XML in inspected parts, invalid hiding flags,
unresolved sheet references and unsupported features such as chartsheets,
alternate markup and default hidden rows return an error. There is no partial
success. The input limits are 8 MiB compressed, 32 MiB expanded total, 8 MiB
per part, 512 ZIP entries, 64 sheets, 200,000 XML nodes per inspected part
and 10,000 findings.

The check cannot identify confidential content, infer what filters or styles
conceal, or examine notes, formulas, embedded objects or visible fields for
sensitive values. It neither edits the workbook nor validates the entire OOXML
schema. Use separate controls for allowed columns and records. Keep untrusted
uploads outside this application profile.

## License

Apache-2.0. See [LICENSE](LICENSE).
