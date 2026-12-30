//! The PDFs the cases edit, and what another program makes of them.
use crate::Result;

pub const PAGES: usize = 6;

/// The number that names a page, before and after the other program.
pub const OURS: usize = 1000;
pub const THEIRS: usize = 9000;

struct Objects(Vec<Vec<u8>>);

impl Objects {
    /// Adds an object and gives its number.
    fn add(&mut self, body: impl Into<Vec<u8>>) -> usize {
        self.0.push(body.into());
        self.0.len()
    }

    fn stream(&mut self, entries: &str, data: &str) -> usize {
        let length = data.len();
        self.add(format!(
            "<<{entries}/Length {length}>>stream\n{data}\nendstream"
        ))
    }

    fn file(&self, root: usize) -> Vec<u8> {
        let (mut out, mut places) = (b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n".to_vec(), vec![]);
        for (index, body) in self.0.iter().enumerate() {
            places.push(out.len());
            out.extend(format!("{} 0 obj\n", index + 1).bytes());
            out.extend(body);
            out.extend(b"\nendobj\n");
        }
        let (table, size) = (out.len(), places.len() + 1);
        out.extend(format!("xref\n0 {size}\n0000000000 65535 f \n").bytes());
        for place in places {
            out.extend(format!("{place:010} 00000 n \n").bytes());
        }
        let trailer = format!("trailer\n<</Size {size}/Root {root} 0 R>>\n");
        out.extend(format!("{trailer}startxref\n{table}\n%%EOF\n").bytes());
        out
    }
}

/// Pages of which no two look or read alike, a form, and a note that says
/// `note`. Nothing is compressed, so an edit can keep the length. `ballast`
/// bytes of an attachment make writing the file take longer.
pub fn pdf(title: &str, base: usize, note: &str, ballast: usize) -> Vec<u8> {
    let mut all = Objects(vec![]);
    let font = all.add("<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>");
    // The tree and the catalogue have to name objects that come after them.
    let (tree, first) = (font + 1, font + 2);
    let pages: Vec<_> = (0..PAGES).map(|n| first + 2 * n).collect();
    let (field, tick, text) = (
        first + 2 * PAGES,
        first + 2 * PAGES + 1,
        first + 2 * PAGES + 2,
    );
    let kids: String = pages.iter().map(|page| format!("{page} 0 R ")).collect();
    all.add(format!("<</Type/Pages/Count {PAGES}/Kids[{kids}]>>"));
    for (index, page) in pages.iter().enumerate() {
        let number = index + 1;
        let annots = match index {
            0 => format!("/Annots[{field} 0 R {tick} 0 R {text} 0 R]"),
            _ => String::new(),
        };
        all.add(format!(
            "<</Type/Page/Parent {tree} 0 R/MediaBox[0 0 612 792]/Contents {} 0 R\
             /Resources<</Font<</Helv {font} 0 R>>>>{annots}>>",
            page + 1
        ));
        let bars: String = (0..=number)
            .map(|bar| {
                let red = number as f64 / 8.0;
                let (blue, left) = (1.0 - bar as f64 / 8.0, 72 + 40 * bar);
                let height = 20 + 30 * number;
                format!("{red} .5 {blue} rg {left} 100 28 {height} re f\n")
            })
            .collect();
        let name = base + number;
        all.stream(
            "",
            &format!(
                "BT 0 g /Helv 17 Tf 72 657 Td ({title} {number:02} contains specimen number \
                 {name} for review.) Tj ET\n{bars}"
            ),
        );
    }
    let look = "/Type/XObject/Subtype/Form";
    let fonts = format!("/Resources<</Font<</Helv {font} 0 R>>>>");
    let words = "/Tx BMC q BT /Helv 12 Tf 0 g 2 8 Td (before) Tj ET Q EMC";
    let border = "/MK<</BC[.3 .3 .3]>>/BS<</W 1/S/S>>/F 4";
    let (words_at, on, off) = (text + 1, text + 2, text + 3);
    all.add(format!(
        "<</Type/Annot/Subtype/Widget/FT/Tx/T(name)/V(before)/DA(/Helv 12 Tf 0 g)\
         /Rect[72 567 300 592]/P {first} 0 R{border}/AP<</N {words_at} 0 R>>>>"
    ));
    all.add(format!(
        "<</Type/Annot/Subtype/Widget/FT/Btn/T(agree)/V/Off/AS/Off/Rect[340 572 360 592]\
         /P {first} 0 R{border}/AP<</N<</Yes {on} 0 R/Off {off} 0 R>>>>>>"
    ));
    all.add(format!(
        "<</Type/Annot/Subtype/Text/Contents({note})/Name/Note/Rect[90 442 110 462]\
         /P {first} 0 R/F 4/C[1 .8 0]>>"
    ));
    all.stream(&format!("{look}/BBox[0 0 228 25]{fonts}"), words);
    all.stream(&format!("{look}/BBox[0 0 20 20]"), "0 g 4 4 12 12 re f");
    all.stream(&format!("{look}/BBox[0 0 20 20]"), "");
    let names = if ballast > 0 {
        // Not worth compressing for whoever would.
        let mut state = 1u32;
        let noise = std::iter::repeat_with(|| {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            char::from(b'!' + (state >> 24) as u8 % 90)
        });
        let data = all.stream(
            "/Type/EmbeddedFile",
            &noise.take(ballast).collect::<String>(),
        );
        format!(
            "/Names<</EmbeddedFiles<</Names[(noise)<</Type/Filespec/F(noise)/EF<</F {data} 0 R>>>>]>>>>"
        )
    } else {
        String::new()
    };
    let root = all.add(format!(
        "<</Type/Catalog/Pages {tree} 0 R{names}/AcroForm<</Fields[{field} 0 R {tick} 0 R]\
         /DR<</Font<</Helv {font} 0 R>>>>/DA(/Helv 12 Tf 0 g)>>>>"
    ));
    all.file(root)
}

/// The document of the cases.
pub fn review() -> Vec<u8> {
    pdf("Chapter", OURS, "earlier", 0)
}

/// Another document, of another length.
pub fn unrelated() -> Vec<u8> {
    pdf("Volume", THEIRS, "outside", 0)
}

/// Changes the note and the text of pages 1 and 5, not the length.
pub fn same_length(old: &[u8]) -> Result<Vec<u8>> {
    let mut new = old.to_vec();
    let number = |base: usize, page: usize| format!("specimen number {}", base + page);
    let mut change = |from: &str, to: &str| {
        let places: Vec<_> = (new.windows(from.len()).enumerate())
            .filter(|(_, bytes)| *bytes == from.as_bytes())
            .map(|(place, _)| place)
            .collect();
        match places[..] {
            [place] if from.len() == to.len() => {
                new[place..place + to.len()].copy_from_slice(to.as_bytes());
                Ok(())
            }
            _ => Err(format!("{from} is there {} times", places.len())),
        }
    };
    change("(earlier)", "(outside)")?;
    for page in [1, 5] {
        change(&number(OURS, page), &number(THEIRS, page))?;
    }
    Ok(new)
}
