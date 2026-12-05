//! Spreadsheet files (export.py): tables to .csv / .xlsx, and a sheet exported before (CSV, TSV
//! or .xlsx) read back into a table. With the small zip and XML readers / writers that needs.

use std::io::{Read, Write};

use serde_json::{Map, Value, json};

use crate::batch::col;

// ------------------------------------------------------------------------------------ Python text

/// Python's repr() of a float: the shortest digits that read back the same, in fixed notation
/// from 1e-4 up to 1e16, else as 1e-05 / 1.5e+16.
pub fn py_repr(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf".into() } else { "-inf".into() };
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0.0".into() } else { "0.0".into() };
    }
    let e = format!("{x:e}");
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    if (-4..16).contains(&exp) {
        let s = format!("{x}");
        if s.contains('.') { s } else { s + ".0" }
    } else {
        format!("{mant}e{}{:02}", if exp < 0 { '-' } else { '+' }, exp.abs())
    }
}

/// str() of a JSON value as Python has it (ints without a point, floats as repr, True / False).
pub fn py_str(v: &Value) -> String {
    match v {
        Value::Null => "None".into(),
        Value::Bool(b) => (if *b { "True" } else { "False" }).into(),
        Value::Number(n) if n.is_f64() => py_repr(n.as_f64().unwrap_or(0.0)),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn is_float(v: &Value) -> bool {
    matches!(v, Value::Number(n) if n.is_f64())
}

fn fnum(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64(),
        _ => None,
    }
}

fn decimals(c: &Value) -> Option<usize> {
    c.get("d").and_then(Value::as_i64).map(|d| d.max(0) as usize)
}

// ------------------------------------------------------------------------------------ CSV

fn csv_field(s: &str, delim: char) -> String {
    if s.chars().any(|c| c == delim || c == '"' || c == '\r' || c == '\n') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn csv_row(fields: &[String]) -> String {
    // Python's csv writes a row of one empty field as ""
    if fields.len() == 1 && fields[0].is_empty() {
        return "\"\"\r\n".into();
    }
    fields.iter().map(|f| csv_field(f, ',')).collect::<Vec<_>>().join(",") + "\r\n"
}

/// export.to_csv: the first sheet as CSV (UTF-8 with a BOM, so Excel reads it right).
pub fn to_csv(sheet: &Value) -> Vec<u8> {
    let cols: Vec<Value> = sheet.get("columns").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out = String::from("\u{feff}");
    out += &csv_row(&cols.iter().map(|c| py_str(c.get("name").unwrap_or(&Value::Null))).collect::<Vec<_>>());
    for row in sheet.get("rows").and_then(Value::as_array).into_iter().flatten() {
        let row = row.as_array().cloned().unwrap_or_default();
        let fields: Vec<String> = cols
            .iter()
            .zip(&row)
            .map(|(c, v)| {
                let v = if fnum(v).is_some_and(|x| !x.is_finite()) { &Value::Null } else { v };
                let ty = c.get("type").and_then(Value::as_str).unwrap_or("text");
                match v {
                    Value::Null => String::new(),
                    Value::Bool(b) if ty == "pct" => format!("{:.*}%", decimals(c).unwrap_or(1), *b as u8 as f64 * 100.0),
                    Value::Number(_) if ty == "pct" => {
                        format!("{:.*}%", decimals(c).unwrap_or(1), fnum(v).unwrap_or(0.0) * 100.0)
                    }
                    _ if is_float(v) && decimals(c).is_some() => format!("{:.*}", decimals(c).unwrap(), fnum(v).unwrap_or(0.0)),
                    other => py_str(other),
                }
            })
            .collect();
        out += &csv_row(&fields);
    }
    out.into_bytes()
}

// ------------------------------------------------------------------------------------ zip

fn crc32(data: &[u8]) -> u32 {
    let mut c = flate2::Crc::new();
    c.update(data);
    c.sum()
}

/// A .zip of (name, bytes), deflated, every file dated 1980-01-01.
pub fn zip_files(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::new(6));
        enc.write_all(data).unwrap();
        let comp = enc.finish().unwrap();
        let crc = crc32(data);
        let offset = out.len() as u32;
        let n = name.as_bytes();
        let head = |sig: u32, central: bool| -> Vec<u8> {
            let mut h = Vec::new();
            h.extend(sig.to_le_bytes());
            if central {
                h.extend(20u16.to_le_bytes()); // made by
            }
            h.extend(20u16.to_le_bytes()); // needed
            h.extend(0x0800u16.to_le_bytes()); // UTF-8 names
            h.extend(8u16.to_le_bytes()); // deflate
            h.extend(0u16.to_le_bytes()); // time
            h.extend(0x0021u16.to_le_bytes()); // date: 1980-01-01
            h.extend(crc.to_le_bytes());
            h.extend((comp.len() as u32).to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((n.len() as u16).to_le_bytes());
            h.extend(0u16.to_le_bytes()); // extra
            if central {
                h.extend(0u16.to_le_bytes()); // comment
                h.extend(0u16.to_le_bytes()); // disk
                h.extend(0u16.to_le_bytes()); // internal attributes
                h.extend((0o600u32 << 16).to_le_bytes()); // external attributes
                h.extend(offset.to_le_bytes());
            }
            h.extend(n);
            h
        };
        out.extend(head(0x0403_4b50, false));
        out.extend(&comp);
        central.extend(head(0x0201_4b50, true));
    }
    let cd_offset = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(cd_offset.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}

fn le16(b: &[u8], i: usize) -> Result<usize, String> {
    b.get(i..i + 2).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize).ok_or_else(|| "File is not a zip file".to_string())
}

fn le32(b: &[u8], i: usize) -> Result<usize, String> {
    b.get(i..i + 4).map(|x| u32::from_le_bytes([x[0], x[1], x[2], x[3]]) as usize).ok_or_else(|| "File is not a zip file".to_string())
}

/// The files of a .zip: {name: (method, compressed bytes, size)} read from its central directory.
pub struct Zip<'a> {
    data: &'a [u8],
    entries: Vec<(String, usize, usize, usize, usize)>, // name, method, local header offset, compressed, size
}

impl<'a> Zip<'a> {
    pub fn open(data: &'a [u8]) -> Result<Zip<'a>, String> {
        let bad = || "File is not a zip file".to_string();
        let start = data.len().saturating_sub(22 + 65535);
        let eocd = (start..data.len().saturating_sub(21)).rev().find(|&i| data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06]).ok_or_else(bad)?;
        let count = le16(data, eocd + 10)?;
        let mut p = le32(data, eocd + 16)?;
        let mut entries = vec![];
        for _ in 0..count {
            if le32(data, p)? != 0x0201_4b50 {
                return Err(bad());
            }
            let method = le16(data, p + 10)?;
            let comp = le32(data, p + 20)?;
            let size = le32(data, p + 24)?;
            let (nl, xl, cl) = (le16(data, p + 28)?, le16(data, p + 30)?, le16(data, p + 32)?);
            let off = le32(data, p + 42)?;
            let name = String::from_utf8_lossy(data.get(p + 46..p + 46 + nl).ok_or_else(bad)?).into_owned();
            entries.push((name, method, off, comp, size));
            p += 46 + nl + xl + cl;
        }
        Ok(Zip { data, entries })
    }

    pub fn names(&self) -> Vec<String> {
        self.entries.iter().map(|e| e.0.clone()).collect()
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>, String> {
        let e = self.entries.iter().find(|e| e.0 == name).ok_or_else(|| format!("There is no item named '{name}' in the archive"))?;
        let (_, method, off, comp, size) = e;
        if le32(self.data, *off)? != 0x0403_4b50 {
            return Err("Bad magic number for file header".into());
        }
        let start = off + 30 + le16(self.data, off + 26)? + le16(self.data, off + 28)?;
        let raw = self.data.get(start..start + comp).ok_or("File is not a zip file")?;
        match method {
            0 => Ok(raw.to_vec()),
            8 => {
                let mut out = Vec::with_capacity(*size);
                flate2::read::DeflateDecoder::new(raw).read_to_end(&mut out).map_err(|e| format!("Error -3 while decompressing data: {e}"))?;
                Ok(out)
            }
            m => Err(format!("That compression method is not supported ({m})")),
        }
    }
}

// ------------------------------------------------------------------------------------ XML

/// An XML element as ElementTree has it: namespace URI, local name, attributes (unprefixed
/// names), the text before its first child, and its children.
#[derive(Debug, Default)]
pub struct El {
    pub ns: String,
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub text: String,
    pub children: Vec<El>,
}

impl El {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.0 == k).map(|a| a.1.as_str())
    }

    fn is(&self, ns: &str, name: &str) -> bool {
        self.ns == ns && self.name == name
    }

    /// ElementTree's iter(tag): this element and every one below it, in document order.
    pub fn iter<'s>(&'s self, ns: &str, name: &str, out: &mut Vec<&'s El>) {
        if self.is(ns, name) {
            out.push(self);
        }
        for c in &self.children {
            c.iter(ns, name, out);
        }
    }

    pub fn find_all<'s>(&'s self, ns: &str, name: &str) -> Vec<&'s El> {
        self.children.iter().filter(|c| c.is(ns, name)).collect()
    }
}

fn unescape(s: &str) -> Result<String, String> {
    if !s.contains('&') {
        return Ok(s.to_string());
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let j = rest[i..].find(';').ok_or("not well-formed (invalid token)")? + i;
        let ent = &rest[i + 1..j];
        let c = match ent {
            "lt" => '<',
            "gt" => '>',
            "amp" => '&',
            "quot" => '"',
            "apos" => '\'',
            _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32).ok_or("reference to invalid character number")?
            }
            _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32).ok_or("reference to invalid character number")?,
            _ => return Err(format!("undefined entity &{ent};")),
        };
        out.push(c);
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// A whole XML document -> its root element (namespaces resolved; comments, processing
/// instructions and the DOCTYPE skipped).
pub fn parse_xml(bytes: &[u8]) -> Result<El, String> {
    let text = String::from_utf8_lossy(bytes);
    let s: &str = text.trim_start_matches('\u{feff}');
    let mut stack: Vec<(El, Vec<(String, String)>)> = vec![]; // element, its namespace declarations
    let mut root: Option<El> = None;
    let mut i = 0;
    let b = s.as_bytes();
    let resolve = |stack: &Vec<(El, Vec<(String, String)>)>, decl: &[(String, String)], prefix: &str| -> String {
        for d in decl.iter().rev().chain(stack.iter().rev().flat_map(|(_, d)| d.iter().rev())) {
            if d.0 == prefix {
                return d.1.clone();
            }
        }
        String::new()
    };
    while i < b.len() {
        if b[i] != b'<' {
            let j = s[i..].find('<').map_or(s.len(), |k| k + i);
            let t = unescape(&s[i..j])?;
            if let Some((top, _)) = stack.last_mut() {
                match top.children.last_mut() {
                    // text after a child is its tail: ElementTree's .text is only what comes first
                    Some(_) => {}
                    None => top.text.push_str(&t),
                }
            }
            i = j;
            continue;
        }
        if s[i..].starts_with("<!--") {
            i = s[i..].find("-->").ok_or("unclosed token")? + i + 3;
            continue;
        }
        if s[i..].starts_with("<![CDATA[") {
            let j = s[i..].find("]]>").ok_or("unclosed CDATA section")? + i;
            if let Some((top, _)) = stack.last_mut()
                && top.children.is_empty()
            {
                top.text.push_str(&s[i + 9..j]);
            }
            i = j + 3;
            continue;
        }
        if s[i..].starts_with("<?") {
            i = s[i..].find("?>").ok_or("unclosed token")? + i + 2;
            continue;
        }
        if s[i..].starts_with("<!") {
            // a DOCTYPE (its internal subset in [...])
            let mut depth = 0;
            let mut j = i;
            while j < b.len() {
                match b[j] {
                    b'[' => depth += 1,
                    b']' => depth -= 1,
                    b'>' if depth == 0 => break,
                    _ => {}
                }
                j += 1;
            }
            i = j + 1;
            continue;
        }
        if s[i..].starts_with("</") {
            let j = s[i..].find('>').ok_or("unclosed token")? + i;
            let (el, _) = stack.pop().ok_or("not well-formed (invalid token)")?;
            match stack.last_mut() {
                Some((p, _)) => p.children.push(el),
                None => root = Some(el),
            }
            i = j + 1;
            continue;
        }
        // a start tag: name, attributes (quoted values may hold '>')
        let mut j = i + 1;
        let mut quote = 0u8;
        while j < b.len() {
            let c = b[j];
            if quote != 0 {
                if c == quote {
                    quote = 0;
                }
            } else if c == b'"' || c == b'\'' {
                quote = c;
            } else if c == b'>' {
                break;
            }
            j += 1;
        }
        if j >= b.len() {
            return Err("unclosed token".into());
        }
        let self_close = b[j - 1] == b'/';
        let inner = &s[i + 1..if self_close { j - 1 } else { j }];
        let name_end = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
        let qname = &inner[..name_end];
        let mut raw_attrs = vec![];
        let mut rest = inner[name_end..].trim_start();
        while !rest.is_empty() {
            let eq = rest.find('=').ok_or("not well-formed (invalid token)")?;
            let k = rest[..eq].trim().to_string();
            let after = rest[eq + 1..].trim_start();
            let q = after.chars().next().ok_or("not well-formed (invalid token)")?;
            if q != '"' && q != '\'' {
                return Err("not well-formed (invalid token)".into());
            }
            let end = after[1..].find(q).ok_or("not well-formed (invalid token)")? + 1;
            raw_attrs.push((k, unescape(&after[1..end])?));
            rest = after[end + 1..].trim_start();
        }
        let mut decl = vec![];
        let mut attrs = vec![];
        for (k, v) in raw_attrs {
            if k == "xmlns" {
                decl.push((String::new(), v));
            } else if let Some(p) = k.strip_prefix("xmlns:") {
                decl.push((p.to_string(), v));
            } else {
                attrs.push((k, v));
            }
        }
        let (prefix, local) = qname.split_once(':').unwrap_or(("", qname));
        let ns = resolve(&stack, &decl, prefix);
        // prefixed attributes are another namespace's: ElementTree keys them "{uri}name"
        let attrs = attrs
            .into_iter()
            .map(|(k, v)| match k.split_once(':') {
                Some((p, l)) => (format!("{{{}}}{l}", resolve(&stack, &decl, p)), v),
                None => (k, v),
            })
            .collect();
        let el = El { ns, name: local.to_string(), attrs, text: String::new(), children: vec![] };
        if self_close {
            match stack.last_mut() {
                Some((p, _)) => p.children.push(el),
                None => root = Some(el),
            }
        } else {
            stack.push((el, decl));
        }
        i = j + 1;
    }
    if !stack.is_empty() {
        return Err("no element found".into());
    }
    root.ok_or_else(|| "no element found".into())
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

// ------------------------------------------------------------------------------------ .xlsx

fn col_letter(i: usize) -> String {
    let mut s = Vec::new();
    let mut i = i + 1;
    while i > 0 {
        let r = (i - 1) % 26;
        i = (i - 1) / 26;
        s.push((b'A' + r as u8) as char);
    }
    s.iter().rev().collect()
}

fn sheet_name(name: Option<&str>, used: &mut Vec<String>) -> String {
    let n: String = name.filter(|n| !n.is_empty()).unwrap_or("Sheet").chars().map(|c| if "[]:*?/\\".contains(c) { '-' } else { c }).take(31).collect();
    let n = if n.is_empty() { "Sheet".to_string() } else { n };
    let (base, mut k, mut n) = (n.clone(), 2, n);
    while used.contains(&n.to_lowercase()) {
        let suffix = format!(" ({k})");
        n = base.chars().take(31usize.saturating_sub(suffix.chars().count())).collect::<String>() + &suffix;
        k += 1;
    }
    used.push(n.to_lowercase());
    n
}

/// export.to_xlsx: a minimal but proper .xlsx: bold frozen header, filters, column widths and
/// number formats (percent columns stay real numbers).
pub fn to_xlsx(sheets: &[Value]) -> Vec<u8> {
    let mut fmts: Vec<String> = vec![];
    let mut style_for = |c: &Value| -> usize {
        let t = c.get("type").and_then(Value::as_str).unwrap_or("text");
        let d = c.get("d").and_then(Value::as_i64);
        let code = match t {
            "pct" => {
                let d = d.unwrap_or(1).max(0) as usize;
                if d > 0 { format!("0.{}%", "0".repeat(d)) } else { "0%".into() }
            }
            "num" | "ms" => match d.filter(|d| *d > 0) {
                Some(d) => format!("0.{}", "0".repeat(d as usize)),
                None => "0".into(),
            },
            "int" => "0".into(),
            _ => return 0,
        };
        match fmts.iter().position(|f| *f == code) {
            Some(i) => i + 2,
            None => {
                fmts.push(code);
                fmts.len() + 1
            }
        }
    };
    let mut used = vec![];
    let (mut sheet_xml, mut names) = (vec![], vec![]);
    for sh in sheets {
        let cols: Vec<Value> = sh.get("columns").and_then(Value::as_array).cloned().unwrap_or_default();
        let rows: Vec<Vec<Value>> =
            sh.get("rows").and_then(Value::as_array).into_iter().flatten().map(|r| r.as_array().cloned().unwrap_or_default()).collect();
        let styles: Vec<usize> = cols.iter().map(&mut style_for).collect();
        let mut widths = vec![];
        for (i, c) in cols.iter().enumerate() {
            let mut longest = py_str(c.get("name").unwrap_or(&Value::Null)).chars().count();
            for row in rows.iter().take(400) {
                let Some(v) = row.get(i).filter(|v| !v.is_null()) else { continue };
                let s = match decimals(c) {
                    Some(d) if is_float(v) => format!("{:.*}", d, fnum(v).unwrap_or(0.0)),
                    _ => py_str(v),
                };
                longest = longest.max(s.chars().count());
            }
            widths.push((longest + 2).clamp(8, 60));
        }
        let mut x = String::new();
        x += "<row r=\"1\">";
        for (i, c) in cols.iter().enumerate() {
            x += &format!("<c r=\"{}1\" t=\"inlineStr\" s=\"1\"><is><t>{}</t></is></c>", col_letter(i), xml_escape(&py_str(c.get("name").unwrap_or(&Value::Null))));
        }
        x += "</row>";
        for (r, row) in rows.iter().enumerate() {
            let r = r + 2;
            x += &format!("<row r=\"{r}\">");
            for (i, _c) in cols.iter().enumerate() {
                let v = row.get(i).unwrap_or(&Value::Null);
                if fnum(v).is_some_and(|f| !f.is_finite()) || v.is_null() || v.as_str() == Some("") {
                    continue;
                }
                let rf = format!("{}{r}", col_letter(i));
                match v {
                    Value::Bool(b) => x += &format!("<c r=\"{rf}\" t=\"b\"><v>{}</v></c>", *b as u8),
                    Value::Number(n) => {
                        let s = if n.is_f64() { py_repr(n.as_f64().unwrap_or(0.0)) } else { n.to_string() };
                        x += &format!("<c r=\"{rf}\" s=\"{}\"><v>{s}</v></c>", styles[i]);
                    }
                    other => x += &format!("<c r=\"{rf}\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>", xml_escape(&py_str(other))),
                }
            }
            x += "</row>";
        }
        let last = format!("{}{}", col_letter(cols.len().saturating_sub(1)), (rows.len() + 1).max(1));
        let cols_xml: String =
            widths.iter().enumerate().map(|(i, w)| format!("<col min=\"{}\" max=\"{}\" width=\"{w}\" customWidth=\"1\"/>", i + 1, i + 1)).collect();
        sheet_xml.push(format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>\
<cols>{cols_xml}</cols><sheetData>{x}</sheetData><autoFilter ref=\"A1:{last}\"/></worksheet>"
        ));
        names.push(sheet_name(sh.get("name").and_then(Value::as_str), &mut used));
    }
    let num_fmts: String = fmts.iter().enumerate().map(|(i, c)| format!("<numFmt numFmtId=\"{}\" formatCode=\"{}\"/>", 164 + i, xml_escape(c))).collect();
    let xfs = String::from("<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/><xf numFmtId=\"0\" fontId=\"1\" fillId=\"2\" borderId=\"0\" applyFont=\"1\" applyFill=\"1\"/>")
        + &(0..fmts.len()).map(|i| format!("<xf numFmtId=\"{}\" fontId=\"0\" fillId=\"0\" borderId=\"0\" applyNumberFormat=\"1\"/>", 164 + i)).collect::<String>();
    let styles_xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">\
<numFmts count=\"{}\">{num_fmts}</numFmts>\
<fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>\
<fills count=\"3\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>\
<fill><patternFill patternType=\"solid\"><fgColor rgb=\"FFF2F2F2\"/><bgColor indexed=\"64\"/></patternFill></fill></fills>\
<borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>\
<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>\
<cellXfs count=\"{}\">{xfs}</cellXfs>\
<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>",
        fmts.len(),
        2 + fmts.len()
    );
    let mut wb = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" \
xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheets>",
    );
    for (i, n) in names.iter().enumerate() {
        wb += &format!("<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"/>", xml_escape(n).replace('"', "&quot;"), i + 1, i + 1);
    }
    wb += "</sheets>";
    if let Some(n) = names.first() {
        let cols = sheets[0].get("columns").and_then(Value::as_array).map_or(0, Vec::len);
        let rows = sheets[0].get("rows").and_then(Value::as_array).map_or(0, Vec::len);
        wb += &format!(
            "<definedNames><definedName name=\"_xlnm._FilterDatabase\" localSheetId=\"0\" hidden=\"1\">'{}'!$A$1:${}${}</definedName></definedNames>",
            xml_escape(n),
            col_letter(cols.saturating_sub(1)),
            rows + 1
        );
    }
    wb += "</workbook>";
    let mut rels = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?><Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">");
    for i in 0..names.len() {
        rels += &format!("<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{}.xml\"/>", i + 1, i + 1);
    }
    rels += &format!("<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/></Relationships>", names.len() + 1);
    let mut ctypes = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
<Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>",
    );
    for i in 0..names.len() {
        ctypes += &format!("<Override PartName=\"/xl/worksheets/sheet{}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>", i + 1);
    }
    ctypes += "</Types>";
    let root_rels = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/>\
</Relationships>";
    let mut files = vec![
        ("[Content_Types].xml".to_string(), ctypes.into_bytes()),
        ("_rels/.rels".to_string(), root_rels.as_bytes().to_vec()),
        ("xl/workbook.xml".to_string(), wb.into_bytes()),
        ("xl/_rels/workbook.xml.rels".to_string(), rels.into_bytes()),
        ("xl/styles.xml".to_string(), styles_xml.into_bytes()),
    ];
    for (i, x) in sheet_xml.into_iter().enumerate() {
        files.push((format!("xl/worksheets/sheet{}.xml", i + 1), x.into_bytes()));
    }
    zip_files(&files)
}

// ------------------------------------------------------------------------------------ reading

/// Python's csv.reader (the excel dialect, `delimiter` given) over text split into lines at \n.
fn read_csv(text: &str, delim: char) -> Result<Vec<Vec<String>>, String> {
    #[derive(PartialEq, Clone, Copy)]
    enum S {
        StartRecord,
        StartField,
        InField,
        InQuoted,
        QuoteInQuoted,
        EatCrnl,
    }
    let mut rows = vec![];
    let mut fields: Vec<String> = vec![];
    let mut field = String::new();
    let mut state = S::StartRecord;
    // None = the end of a line
    let mut lines = text.split_inclusive('\n').peekable();
    fn save(fields: &mut Vec<String>, field: &mut String) {
        fields.push(std::mem::take(field));
    }
    loop {
        let Some(line) = lines.next() else {
            // the end: a field still open is kept (not strict)
            if !field.is_empty() || state == S::InQuoted {
                save(&mut fields, &mut field);
                rows.push(std::mem::take(&mut fields));
            }
            break;
        };
        for c in line.chars().map(Some).chain(std::iter::once(None)) {
            let eol = c.is_none();
            let nl = matches!(c, Some('\n') | Some('\r'));
            match state {
                S::StartRecord | S::StartField => {
                    if state == S::StartRecord {
                        if eol {
                            // an empty line: an empty record
                            break;
                        }
                        if nl {
                            state = S::EatCrnl;
                            continue;
                        }
                    }
                    if nl || eol {
                        save(&mut fields, &mut field);
                        state = if eol { S::StartRecord } else { S::EatCrnl };
                    } else if c == Some('"') {
                        state = S::InQuoted;
                    } else if c == Some(delim) {
                        save(&mut fields, &mut field);
                        state = S::StartField;
                    } else {
                        field.push(c.unwrap());
                        state = S::InField;
                    }
                }
                S::InField => {
                    if nl || eol {
                        save(&mut fields, &mut field);
                        state = if eol { S::StartRecord } else { S::EatCrnl };
                    } else if c == Some(delim) {
                        save(&mut fields, &mut field);
                        state = S::StartField;
                    } else {
                        field.push(c.unwrap());
                    }
                }
                S::InQuoted => {
                    if eol {
                    } else if c == Some('"') {
                        state = S::QuoteInQuoted;
                    } else {
                        field.push(c.unwrap());
                    }
                }
                S::QuoteInQuoted => {
                    if c == Some('"') {
                        field.push('"');
                        state = S::InQuoted;
                    } else if c == Some(delim) {
                        save(&mut fields, &mut field);
                        state = S::StartField;
                    } else if nl || eol {
                        save(&mut fields, &mut field);
                        state = if eol { S::StartRecord } else { S::EatCrnl };
                    } else {
                        field.push(c.unwrap());
                        state = S::InField;
                    }
                }
                S::EatCrnl => {
                    if nl {
                    } else if eol {
                        state = S::StartRecord;
                    } else {
                        return Err("new-line character seen in unquoted field - do you need to open the file with newline=''?".into());
                    }
                }
            }
        }
        if state == S::StartRecord {
            rows.push(std::mem::take(&mut fields));
        }
    }
    Ok(rows)
}

/// `^[-+]?(\d+\.?\d*|\.\d+)([eE][-+]?\d+)?$`
fn is_num(t: &str) -> bool {
    let b = t.as_bytes();
    let mut i = 0;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        i += 1;
    }
    let d0 = i;
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    if i > d0 {
        if i < b.len() && b[i] == b'.' {
            i += 1;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
        }
    } else {
        if i >= b.len() || b[i] != b'.' {
            return false;
        }
        i += 1;
        let f0 = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == f0 {
            return false;
        }
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
            i += 1;
        }
        let e0 = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        if i == e0 {
            return false;
        }
    }
    i == b.len()
}

/// Python's float() of a cell.
fn to_float(v: &Value) -> Result<f64, String> {
    match v {
        Value::Number(n) => Ok(n.as_f64().unwrap_or(0.0)),
        Value::Bool(b) => Ok(*b as u8 as f64),
        Value::String(s) => s.trim().parse::<f64>().map_err(|_| format!("could not convert string to float: '{s}'")),
        _ => Err("float() argument must be a string or a real number".into()),
    }
}

fn whole(f: f64) -> Value {
    if f.abs() < 9.2e18 { json!(f as i64) } else { json!(f) }
}

const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

fn xlsx_grid(data: &[u8]) -> Result<Vec<Vec<Value>>, String> {
    let z = Zip::open(data)?;
    let names = z.names();
    let mut shared = vec![];
    if names.iter().any(|n| n == "xl/sharedStrings.xml") {
        let root = parse_xml(&z.read("xl/sharedStrings.xml")?)?;
        for si in root.find_all(MAIN, "si") {
            let mut ts = vec![];
            si.iter(MAIN, "t", &mut ts);
            shared.push(ts.iter().map(|t| t.text.as_str()).collect::<String>());
        }
    }
    let mut sheets: Vec<&String> = names
        .iter()
        .filter(|n| {
            n.strip_prefix("xl/worksheets/sheet")
                .and_then(|r| r.strip_suffix(".xml"))
                .is_some_and(|d| !d.is_empty() && d.chars().all(|c| c.is_ascii_digit()))
        })
        .collect();
    sheets.sort();
    let first = sheets.first().ok_or("no worksheet in the file")?;
    let root = parse_xml(&z.read(first)?)?;
    let mut rows = vec![];
    root.iter(MAIN, "row", &mut rows);
    let mut grid = vec![];
    for row in rows {
        let mut cells: Vec<(usize, Value)> = vec![];
        for c in row.find_all(MAIN, "c") {
            let t = c.get("t");
            let v = if t == Some("inlineStr") {
                let mut ts = vec![];
                c.iter(MAIN, "t", &mut ts);
                json!(ts.iter().map(|t| t.text.as_str()).collect::<String>())
            } else {
                match c.find_all(MAIN, "v").first() {
                    None => Value::Null,
                    Some(ve) => {
                        let v = ve.text.clone();
                        match t {
                            Some("s") => {
                                let i: usize = v.trim().parse().map_err(|_| format!("invalid literal for int() with base 10: '{v}'"))?;
                                json!(shared.get(i).ok_or("list index out of range")?)
                            }
                            Some("b") => json!(v == "1"),
                            Some("str") | Some("e") => json!(v),
                            _ => {
                                let f = to_float(&json!(v))?;
                                let up = v.to_uppercase();
                                if f.fract() == 0.0 && f.is_finite() && !v.contains('.') && !up.contains('E') { whole(f) } else { json!(f) }
                            }
                        }
                    }
                }
            };
            let r = c.get("r").ok_or("expected string or bytes-like object, got 'NoneType'")?;
            let letters: String = r.chars().take_while(|ch| ch.is_ascii_uppercase()).collect();
            if letters.is_empty() {
                return Err("'NoneType' object has no attribute 'group'".into());
            }
            let idx = letters.chars().fold(0usize, |n, ch| n * 26 + (ch as usize - 64)) - 1;
            match cells.iter_mut().find(|x| x.0 == idx) {
                Some(x) => x.1 = v,
                None => cells.push((idx, v)),
            }
        }
        if !cells.is_empty() {
            let max = cells.iter().map(|x| x.0).max().unwrap();
            grid.push((0..=max).map(|i| cells.iter().find(|x| x.0 == i).map_or(Value::Null, |x| x.1.clone())).collect());
        }
    }
    Ok(grid)
}

/// export.read_sheet: a CSV / TSV or .xlsx (first sheet) -> {name, columns, rows}: the first row
/// is the header; columns whose cells are all numbers become number columns, all "12.3%" cells
/// percent columns.
pub fn read_sheet(data: &[u8], name: &str) -> Result<Value, String> {
    let base = [".csv", ".tsv", ".txt", ".xlsx"]
        .iter()
        .find(|e| {
            let k = name.len().wrapping_sub(e.len());
            name.len() >= e.len() && name.is_char_boundary(k) && name[k..].eq_ignore_ascii_case(e)
        })
        .map_or(name.to_string(), |e| name[..name.len() - e.len()].to_string());
    let grid: Vec<Vec<Value>> = if data.starts_with(b"PK") {
        xlsx_grid(data)?
    } else {
        let text = String::from_utf8_lossy(data);
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        let first = text.split('\n').next().unwrap_or("");
        let delim = if first.matches('\t').count() > first.matches(',').count() {
            '\t'
        } else if first.contains(',') {
            ','
        } else {
            ';'
        };
        read_csv(text, delim)?.into_iter().map(|r| r.into_iter().map(Value::String).collect()).collect()
    };
    let empty = |v: &Value| v.is_null() || v.as_str() == Some("");
    let grid: Vec<Vec<Value>> = grid.into_iter().filter(|r| r.iter().any(|v| !empty(v))).collect();
    if grid.is_empty() {
        return Err("the file is empty".into());
    }
    let mut header: Vec<String> = grid[0].iter().map(|v| if v.is_null() { String::new() } else { py_str(v) }).collect();
    let width = header.len().max(grid.iter().map(Vec::len).max().unwrap_or(0));
    for i in header.len()..width {
        header.push(format!("Column {}", i + 1));
    }
    let mut rows: Vec<Vec<Value>> = grid[1..]
        .iter()
        .map(|r| {
            let mut r = r.clone();
            r.resize(width, Value::Null);
            r
        })
        .collect();
    let mut cols = vec![];
    for (i, h) in header.iter().enumerate() {
        let vals: Vec<&Value> = rows.iter().map(|r| &r[i]).filter(|v| !empty(v)).collect();
        let texts: Vec<String> = vals.iter().map(|v| py_str(v).trim().to_string()).collect();
        let numeric = !vals.is_empty()
            && vals.iter().zip(&texts).all(|(v, t)| matches!(v, Value::Number(_)) || is_num(t));
        if numeric {
            let dec = texts
                .iter()
                .map(|t| if t.contains('.') && !t.to_lowercase().contains('e') { t.split('.').nth(1).map_or(0, |x| x.chars().count()) } else { 0 })
                .max()
                .unwrap_or(0);
            for r in rows.iter_mut() {
                r[i] = if empty(&r[i]) {
                    Value::Null
                } else {
                    let f = to_float(&r[i])?;
                    if dec == 0 && f.fract() == 0.0 && f.is_finite() { whole(f) } else { json!(f) }
                };
            }
            cols.push(if dec > 0 { col(h, "num", Some(dec.min(6) as i64)) } else { col(h, "int", None) });
        } else if !vals.is_empty() && texts.iter().all(|t| t.ends_with('%') && is_num(&t[..t.len() - 1])) {
            let dec = texts
                .iter()
                .map(|t| if t.contains('.') { t[..t.len() - 1].split('.').nth(1).map_or(0, |x| x.chars().count()) } else { 0 })
                .max()
                .unwrap_or(0);
            for r in rows.iter_mut() {
                r[i] = if empty(&r[i]) {
                    Value::Null
                } else {
                    let t = py_str(&r[i]).trim().to_string();
                    json!(to_float(&json!(t[..t.len() - 1].to_string()))? / 100.0)
                };
            }
            cols.push(col(h, "pct", Some(dec as i64)));
        } else {
            for r in rows.iter_mut() {
                if r[i].is_null() {
                    r[i] = json!("");
                }
            }
            cols.push(col(h, "text", None));
        }
    }
    Ok(json!({"name": if base.is_empty() { "Imported sheet".to_string() } else { base }, "columns": cols, "rows": rows}))
}

/// webapi._file: table(s) built by the page -> a .xlsx / .csv download: (bytes, content type,
/// extra headers).
pub fn file(body: &Value) -> Result<(Vec<u8>, String, Map<String, Value>), String> {
    let sheets: Vec<Value> = body.get("sheets").filter(|s| crate::value::jtruthy(s)).and_then(Value::as_array).cloned().unwrap_or_default();
    let fmt = body.get("format").and_then(Value::as_str).unwrap_or("xlsx");
    let raw_name = match body.get("name").filter(|n| crate::value::jtruthy(n)) {
        Some(Value::String(s)) => s.clone(),
        Some(v) => py_str(v),
        None => "recoilsim".into(),
    };
    let mut name: String = raw_name.chars().filter(|c| c.is_alphanumeric() || " -_().".contains(*c)).collect();
    if name.is_empty() {
        name = "recoilsim".into();
    }
    let (data, ctype, ext) = if fmt == "csv" {
        let first = sheets.first().ok_or("IndexError: list index out of range")?;
        (to_csv(first), "text/csv; charset=utf-8", "csv")
    } else {
        (to_xlsx(&sheets), "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet", "xlsx")
    };
    let mut extra = Map::new();
    extra.insert("Content-Disposition".into(), json!(format!("attachment; filename=\"{name}.{ext}\"")));
    extra.insert("Cache-Control".into(), json!("no-store"));
    Ok((data, ctype.into(), extra))
}
