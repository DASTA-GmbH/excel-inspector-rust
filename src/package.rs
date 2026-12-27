use crate::{InspectError::*, Result};
use roxmltree::{Document, Node, ParsingOptions};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Cursor, Read};
use zip::ZipArchive;

const MIB: usize = 1024 * 1024;
const PART_LIMIT: usize = 8 * MIB;
const TOTAL_LIMIT: usize = 32 * MIB;
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const CT: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const BOOK: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml";
const SHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
pub(super) const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

type Parts = BTreeMap<String, Vec<u8>>;

fn simple_path(name: &str) -> bool {
    !name.is_empty()
        && !name.contains(['\\', '%', '?', '#', ':', '\0'])
        && name
            .split('/')
            .all(|segment| !matches!(segment, "" | "." | ".."))
}

pub(super) fn unpack(bytes: &[u8]) -> Result<Parts> {
    if bytes.len() > PART_LIMIT {
        return Err(LimitExceeded);
    }
    let mut zip = ZipArchive::new(Cursor::new(bytes)).map_err(|_| InvalidPackage)?;
    if zip.len() > 512 {
        return Err(LimitExceeded);
    }
    if zip.offset() != 0
        || zip.has_duplicate_names()
        || zip.has_overlapping_files().map_err(|_| InvalidPackage)?
    {
        return Err(InvalidPackage);
    }
    zip.validate_header_consistency()
        .map_err(|_| InvalidPackage)?;
    let mut remaining = TOTAL_LIMIT;
    let mut parts = Parts::new();
    let mut names = BTreeSet::new();
    for i in 0..zip.len() {
        let file = zip.by_index(i).map_err(|_| InvalidPackage)?;
        let name = file.name().map_err(|_| InvalidPackage)?.into_owned();
        if file.is_symlink() || file.encrypted() || !simple_path(name.trim_end_matches('/')) {
            return Err(Unsupported);
        }
        if !names.insert(name.to_ascii_lowercase()) {
            return Err(InvalidPackage);
        }
        let size = file.size();
        let limit = PART_LIMIT.min(remaining);
        if size > limit as u64 {
            return Err(LimitExceeded);
        }
        // Read through EOF for CRC verification. Do not rely on declared sizes alone.
        let mut data = Vec::new();
        file.take(limit as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| InvalidPackage)?;
        if data.len() > limit {
            return Err(LimitExceeded);
        }
        if data.len() as u64 != size {
            return Err(InvalidPackage);
        }
        remaining -= data.len();
        if !name.ends_with('/') {
            parts.insert(name, data);
        }
    }
    Ok(parts)
}

pub(super) fn xml(bytes: &[u8]) -> Result<Document<'_>> {
    let source = std::str::from_utf8(bytes).map_err(|_| InvalidXml)?;
    let text = source.strip_prefix('\u{feff}').unwrap_or(source);
    if let Some(prolog) = text
        .strip_prefix("<?xml")
        .filter(|p| p.starts_with(char::is_whitespace))
    {
        let (declaration, _) = prolog.split_once("?>").ok_or(InvalidXml)?;
        if let Some((_, rest)) = declaration.split_once("encoding") {
            let quoted = rest
                .trim_start()
                .strip_prefix('=')
                .ok_or(InvalidXml)?
                .trim_start();
            let quote = quoted
                .chars()
                .next()
                .filter(|c| matches!(c, '\'' | '"'))
                .ok_or(InvalidXml)?;
            let (encoding, _) = quoted[1..].split_once(quote).ok_or(InvalidXml)?;
            if !encoding.eq_ignore_ascii_case("UTF-8") {
                return Err(Unsupported);
            }
        }
    }
    if source.contains("<!DOCTYPE") {
        return Err(Unsupported);
    }
    let doc = Document::parse_with_options(
        source,
        ParsingOptions {
            nodes_limit: 200_000,
            ..Default::default()
        },
    )
    .map_err(|e| {
        if matches!(e, roxmltree::Error::NodesLimitReached) {
            LimitExceeded
        } else {
            InvalidXml
        }
    })?;
    if doc
        .descendants()
        .any(|n| n.has_tag_name("AlternateContent"))
    {
        return Err(Unsupported);
    }
    Ok(doc)
}

fn part<'a>(parts: &'a Parts, name: &str) -> Result<&'a [u8]> {
    parts.get(name).map(Vec::as_slice).ok_or(InvalidPackage)
}

// A plain roxmltree name query can also match namespaced extension attributes.
pub(super) fn plain<'a>(node: Node<'a, '_>, name: &str) -> Option<&'a str> {
    node.attributes()
        .find(|a| a.namespace().is_none() && a.name() == name)
        .map(|a| a.value())
}

pub(super) fn attr<'a>(node: Node<'a, '_>, name: &str) -> Result<&'a str> {
    plain(node, name)
        .filter(|s| !s.trim().is_empty())
        .ok_or(InvalidXml)
}

pub(super) fn one<'a, 'b>(parent: Node<'a, 'b>, name: &str) -> Result<Node<'a, 'b>> {
    let mut matches = parent.children().filter(|n| n.has_tag_name((MAIN, name)));
    let child = matches.next().ok_or(InvalidXml)?;
    if matches.next().is_some() {
        return Err(InvalidXml);
    }
    Ok(child)
}

fn content_types(parts: &Parts) -> Result<BTreeSet<String>> {
    let doc = xml(part(parts, "[Content_Types].xml")?)?;
    let root = doc.root_element();
    if !root.has_tag_name((CT, "Types")) {
        return Err(InvalidXml);
    }
    let mut book = false;
    let mut sheets = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for n in root.children().filter(Node::is_element) {
        if n.has_tag_name((CT, "Default")) {
            continue;
        }
        if !n.has_tag_name((CT, "Override")) {
            return Err(Unsupported);
        }
        let name = attr(n, "PartName")?.strip_prefix('/').ok_or(InvalidXml)?;
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(InvalidXml);
        }
        match attr(n, "ContentType")? {
            BOOK if name == "xl/workbook.xml" => book = true,
            SHEET => {
                sheets.insert(name.to_owned());
            }
            _ => {}
        }
    }
    if !book {
        return Err(Unsupported);
    }
    Ok(sheets)
}

// Resolve workbook relationships by ID. ZIP order and sheetId are not tab positions.
fn links(parts: &Parts, root_level: bool) -> Result<BTreeMap<String, String>> {
    let file = if root_level {
        "_rels/.rels"
    } else {
        "xl/_rels/workbook.xml.rels"
    };
    let kind = if root_level {
        "officeDocument"
    } else {
        "worksheet"
    };
    let expected = format!("{OFFICE}/{kind}");
    let doc = xml(part(parts, file)?)?;
    let root = doc.root_element();
    if !root.has_tag_name((REL, "Relationships")) {
        return Err(InvalidXml);
    }
    let mut ids = BTreeSet::new();
    let mut links = BTreeMap::new();
    for n in root.children().filter(Node::is_element) {
        if !n.has_tag_name((REL, "Relationship")) {
            return Err(InvalidXml);
        }
        let id = attr(n, "Id")?;
        if !ids.insert(id) {
            return Err(InvalidXml);
        }
        if attr(n, "Type")? != expected {
            continue;
        }
        if plain(n, "TargetMode").is_some_and(|s| s != "Internal") {
            return Err(Unsupported);
        }
        let target = attr(n, "Target")?;
        let path = match target.strip_prefix('/') {
            Some(abs) => abs.to_owned(),
            None if root_level => target.to_owned(),
            None => format!("xl/{target}"),
        };
        if !simple_path(&path) {
            return Err(Unsupported);
        }
        links.insert(id.to_owned(), path);
    }
    Ok(links)
}

pub(super) struct Sheet<'a> {
    pub xml: &'a [u8],
    pub hidden: Option<bool>,
}

pub(super) fn workbook(parts: &Parts) -> Result<Vec<Sheet<'_>>> {
    let mut expected = content_types(parts)?;
    if parts.keys().any(|key| {
        key.starts_with("xl/worksheets/") && key.ends_with(".xml") && !expected.contains(key)
    }) {
        return Err(InvalidPackage);
    }
    let package = links(parts, true)?;
    if package.len() != 1 || !package.values().any(|p| p == "xl/workbook.xml") {
        return Err(InvalidPackage);
    }
    let mut targets = links(parts, false)?;
    let doc = xml(part(parts, "xl/workbook.xml")?)?;
    let root = doc.root_element();
    if !root.has_tag_name((MAIN, "workbook")) {
        return Err(Unsupported);
    }
    let mut result = Vec::new();
    let mut ids = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut visible = false;
    let list = one(root, "sheets")?;
    for n in list.children().filter(Node::is_element) {
        if !n.has_tag_name((MAIN, "sheet")) {
            return Err(Unsupported);
        }
        if result.len() >= 64 {
            return Err(LimitExceeded);
        }
        let id = attr(n, "sheetId")?.parse::<u32>().map_err(|_| InvalidXml)?;
        if id == 0 || !ids.insert(id) || !names.insert(attr(n, "name")?.to_lowercase()) {
            return Err(InvalidXml);
        }
        let rel = n.attribute((OFFICE, "id")).ok_or(InvalidXml)?;
        let target = targets.remove(rel).ok_or(InvalidPackage)?;
        if !target.starts_with("xl/worksheets/") || !expected.remove(&target) {
            return Err(InvalidPackage);
        }
        let hidden = match plain(n, "state") {
            None | Some("visible") => {
                visible = true;
                None
            }
            Some("hidden") => Some(false),
            Some("veryHidden") => Some(true),
            _ => return Err(InvalidXml),
        };
        result.push(Sheet {
            xml: part(parts, &target)?,
            hidden,
        });
    }
    if !visible || !expected.is_empty() || !targets.is_empty() {
        return Err(InvalidPackage);
    }
    Ok(result)
}
