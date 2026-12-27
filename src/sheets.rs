use crate::{
    Finding,
    InspectError::*,
    Result,
    package::{MAIN, attr, one, plain, xml},
};
use roxmltree::Node;

pub(super) fn record(report: &mut Vec<Finding>, finding: Finding) -> Result<()> {
    if report.len() >= 10_000 {
        return Err(LimitExceeded);
    }
    report.push(finding);
    Ok(())
}

fn flag(n: Node<'_, '_>, name: &str) -> Result<bool> {
    match plain(n, name).map(str::trim) {
        None | Some("false" | "0") => Ok(false),
        Some("true" | "1") => Ok(true),
        _ => Err(InvalidXml),
    }
}
fn index(n: Node<'_, '_>, name: &str, max: u32) -> Result<u32> {
    let value = attr(n, name)?.parse().map_err(|_| InvalidXml)?;
    if (1..=max).contains(&value) {
        Ok(value)
    } else {
        Err(InvalidXml)
    }
}

pub(super) fn scan(bytes: &[u8], sheet: u32, report: &mut Vec<Finding>) -> Result<()> {
    let doc = xml(bytes)?;
    let root = doc.root_element();
    if !root.has_tag_name((MAIN, "worksheet")) {
        return Err(Unsupported);
    }
    let data = one(root, "sheetData")?;
    let mut previous_row = 0;
    for node in root.descendants().filter(Node::is_element) {
        let parent = node.parent_element();
        let tag = node.tag_name();
        if (parent == Some(data) && !node.has_tag_name((MAIN, "row")))
            || (parent.is_some_and(|p| p.has_tag_name((MAIN, "cols")))
                && !node.has_tag_name((MAIN, "col")))
            || (plain(node, "hidden").is_some() && !matches!(tag.name(), "row" | "col"))
        {
            return Err(Unsupported);
        }
        match tag.name() {
            "sheetFormatPr" if flag(node, "zeroHeight")? => return Err(Unsupported),
            "row" => {
                if tag.namespace() != Some(MAIN) || parent != Some(data) {
                    return Err(InvalidXml);
                }
                let row = index(node, "r", 1_048_576)?;
                if row <= previous_row {
                    return Err(InvalidXml);
                }
                previous_row = row;
                if flag(node, "hidden")? {
                    record(report, Finding::HiddenRow { sheet, row })?;
                }
            }
            "col" => {
                if tag.namespace() != Some(MAIN)
                    || !parent.is_some_and(|p| {
                        p.has_tag_name((MAIN, "cols")) && p.parent_element() == Some(root)
                    })
                {
                    return Err(InvalidXml);
                }
                let first = index(node, "min", 16_384)?;
                let last = index(node, "max", 16_384)?;
                if first > last {
                    return Err(InvalidXml);
                }
                if flag(node, "hidden")? {
                    record(report, Finding::HiddenColumns { sheet, first, last })?;
                }
            }
            _ => {}
        }
    }
    Ok(())
}
