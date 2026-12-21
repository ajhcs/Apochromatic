//! Small archives and workbooks built in memory for tests.

use miniz_oxide::deflate::compress_to_vec;

use super::read_at::ReadAt;

pub(crate) struct Bytes(pub Vec<u8>);

impl ReadAt for Bytes {
    fn len(&self) -> u64 {
        self.0.len() as u64
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        let start = usize::try_from(offset)
            .unwrap_or(usize::MAX)
            .min(self.0.len());
        let count = buf.len().min(self.0.len() - start);
        buf[..count].copy_from_slice(&self.0[start..start + count]);
        Ok(count)
    }
}

pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for byte in data {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = if crc & 1 == 1 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub(crate) struct Part<'a> {
    pub name: &'a str,
    pub data: &'a [u8],
    pub deflate: bool,
}

/// A ZIP archive; with `zip64` the sizes and offsets are written the long way.
pub(crate) fn zip(parts: &[Part<'_>], zip64: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut directory = Vec::new();
    for part in parts {
        let packed = if part.deflate {
            compress_to_vec(part.data, 1)
        } else {
            part.data.to_vec()
        };
        let method: u16 = if part.deflate { 8 } else { 0 };
        let offset = out.len() as u64;
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&[20, 0, 0, 0]);
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&crc32(part.data).to_le_bytes());
        out.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        out.extend_from_slice(&(part.data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(part.name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(part.name.as_bytes());
        out.extend_from_slice(&packed);

        directory.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        directory.extend_from_slice(&[20, 0, 20, 0, 0, 0]);
        directory.extend_from_slice(&method.to_le_bytes());
        directory.extend_from_slice(&[0, 0, 0, 0]);
        directory.extend_from_slice(&crc32(part.data).to_le_bytes());
        let extra: Vec<u8> = if zip64 {
            let mut extra = vec![1, 0, 24, 0];
            extra.extend_from_slice(&(part.data.len() as u64).to_le_bytes());
            extra.extend_from_slice(&(packed.len() as u64).to_le_bytes());
            extra.extend_from_slice(&offset.to_le_bytes());
            extra
        } else {
            Vec::new()
        };
        let long = |value: u64| if zip64 { 0xFFFF_FFFFu32 } else { value as u32 };
        directory.extend_from_slice(&long(packed.len() as u64).to_le_bytes());
        directory.extend_from_slice(&long(part.data.len() as u64).to_le_bytes());
        directory.extend_from_slice(&(part.name.len() as u16).to_le_bytes());
        directory.extend_from_slice(&(extra.len() as u16).to_le_bytes());
        directory.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        directory.extend_from_slice(&long(offset).to_le_bytes());
        directory.extend_from_slice(part.name.as_bytes());
        directory.extend_from_slice(&extra);
    }
    let directory_at = out.len() as u64;
    out.extend_from_slice(&directory);
    if zip64 {
        let record = out.len() as u64;
        out.extend_from_slice(&0x0606_4b50u32.to_le_bytes());
        out.extend_from_slice(&44u64.to_le_bytes());
        out.extend_from_slice(&[45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&(parts.len() as u64).to_le_bytes());
        out.extend_from_slice(&(parts.len() as u64).to_le_bytes());
        out.extend_from_slice(&(directory.len() as u64).to_le_bytes());
        out.extend_from_slice(&directory_at.to_le_bytes());
        out.extend_from_slice(&0x0706_4b50u32.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&record.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
    }
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&[0, 0, 0, 0]);
    let count = if zip64 { 0xFFFF } else { parts.len() as u16 };
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    let long = |value: u64| if zip64 { 0xFFFF_FFFFu32 } else { value as u32 };
    out.extend_from_slice(&long(directory.len() as u64).to_le_bytes());
    out.extend_from_slice(&long(directory_at).to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

pub(crate) const MAIN: &str = r#"xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships""#;

/// A workbook with two sheets, one with every kind of cell and one written
/// with a namespace prefix.
pub(crate) fn sample_parts() -> Vec<(String, Vec<u8>)> {
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/></Types>"#;
    let root = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="/xl/workbook.xml"/></Relationships>"#;
    let book = format!(
        r#"<workbook {MAIN}><workbookPr date1904="0"/><bookViews><workbookView activeTab="1"/></bookViews><sheets><sheet name="Data &amp; more" sheetId="1" r:id="rId1"/><sheet name="Prefixed" sheetId="2" state="hidden" r:id="rId2"/></sheets></workbook>"#
    );
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/>
<Relationship Id="rId2" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="/xl/worksheets/sheet2.xml"/>
<Relationship Id="rId3" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>
<Relationship Id="rId4" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings" Target="sharedStrings.xml"/></Relationships>"#;
    let styles = format!(
        r#"<styleSheet {MAIN}><numFmts count="1"><numFmt numFmtId="164" formatCode="0.0&quot; kg&quot;"/></numFmts>
<fonts count="2"><font><sz val="11"/></font><font><b/><sz val="11"/></font></fonts>
<fills count="2"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill></fills>
<borders count="1"><border/></borders>
<cellXfs count="4"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/><xf numFmtId="14" fontId="0" fillId="0" borderId="0"/><xf numFmtId="164" fontId="1" fillId="0" borderId="0"/><xf numFmtId="4" fontId="0" fillId="0" borderId="0"/></cellXfs></styleSheet>"#
    );
    let strings = format!(
        r#"<sst {MAIN} count="4" uniqueCount="4"><si><t>Name</t></si><si><r><rPr><b/></rPr><t>Rich </t></r><r><t>text &amp; more</t></r><rPh sb="0" eb="1"><t>ph</t></rPh></si><si><t xml:space="preserve">  padded  </t></si><si/></sst>"#
    );
    let sheet1 = format!(
        r#"<worksheet {MAIN}><sheetPr><tabColor rgb="FF00B050"/></sheetPr><dimension ref="A1:E5"/><sheetViews><sheetView rightToLeft="1" showGridLines="0"><pane xSplit="1" ySplit="2" state="frozen"/></sheetView></sheetViews><sheetFormatPr defaultRowHeight="15"/><cols><col min="1" max="2" width="10" customWidth="1"/><col min="4" max="4" width="0" hidden="1"/></cols>
<sheetData>
<row r="1" ht="30" customHeight="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>2</v></c><c r="D1" t="s"><v>3</v></c></row>
<row r="2"><c r="A2"><v>1234.5</v></c><c r="B2" s="3"><v>1234.5</v></c><c r="C2" s="1"><v>45000</v></c><c r="D2" t="b"><v>1</v></c><c r="E2" t="e"><v>#N/A</v></c></row>
<row><c s="2"><v>2.25</v></c><c t="inlineStr"><is><t>in&amp;line</t></is></c><c t="str"><f>A1</f><v>Name</v></c></row>
<row r="5" hidden="1"><c r="A5"><v>9</v></c></row>
<row r="4"><c r="B4"><v>1</v></c></row>
</sheetData><mergeCells count="1"><mergeCell ref="A1:B2"/></mergeCells><conditionalFormatting sqref="A1"><cfRule type="cellIs" priority="1"/></conditionalFormatting></worksheet>"#
    );
    let sheet2 = r#"<x:worksheet xmlns:x="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><x:sheetData><x:row r="1"><x:c r="A1" t="inlineStr"><x:is><x:t>prefixed</x:t></x:is></x:c><x:c r="C1"><x:v>3</x:v></x:c></x:row><x:row r="3"><x:c r="B3"><x:v>0.5</x:v></x:c></x:row></x:sheetData></x:worksheet>"#.to_owned();
    vec![
        ("[Content_Types].xml".into(), types.into()),
        ("_rels/.rels".into(), root.into()),
        ("xl/workbook.xml".into(), book.into_bytes()),
        ("xl/_rels/workbook.xml.rels".into(), rels.into()),
        ("xl/styles.xml".into(), styles.into_bytes()),
        ("xl/sharedStrings.xml".into(), strings.into_bytes()),
        ("xl/worksheets/sheet1.xml".into(), sheet1.into_bytes()),
        ("xl/worksheets/sheet2.xml".into(), sheet2.into_bytes()),
    ]
}

pub(crate) fn sample_workbook(zip64: bool) -> Vec<u8> {
    let parts = sample_parts();
    let list: Vec<Part<'_>> = parts
        .iter()
        .enumerate()
        .map(|(at, (name, data))| Part {
            name,
            data,
            deflate: at % 2 == 0,
        })
        .collect();
    zip(&list, zip64)
}
