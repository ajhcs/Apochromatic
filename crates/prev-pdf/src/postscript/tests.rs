use super::*;

const SHORT: Limits = Limits {
    page: Duration::from_millis(400),
    total: Duration::from_secs(3),
    memory: 300 << 20,
};

fn run(program: &str) -> PostScript {
    run_bytes(program.as_bytes(), SHORT).unwrap_or_else(|error| panic!("{program}: {error}"))
}

/// Runs a program to its end.
fn run_bytes(program: &[u8], limits: Limits) -> Result<PostScript> {
    let mut source = PostScript::open(program, false, limits)?;
    let start = Instant::now();
    while source.grow() == Growth::More {
        assert!(start.elapsed() < Duration::from_secs(20), "it did not stop");
    }
    Ok(source)
}

fn text(source: PostScript, page: usize) -> String {
    let document = MadeDocument::new(source).unwrap();
    words(&document, page)
}

fn words(document: &dyn Document, page: usize) -> String {
    let layout = document.display(page).unwrap().text().unwrap();
    let lines: Vec<_> = layout
        .lines
        .iter()
        .map(|line| {
            line.chars
                .iter()
                .map(|char| char.character)
                .collect::<String>()
                .trim()
                .to_owned()
        })
        .collect();
    lines.join(" ")
}

const PAGE: &str = "/Times-Roman findfont 20 scalefont setfont 72 700 moveto (Before it) show ";

/// Draws, does something bad, and says afterwards whether it worked.
fn attempt(bad: &str) -> String {
    text(
        run(&format!(
            "%!PS\n{PAGE} 72 600 moveto {{ {bad} (DONE) show }} stopped {{(refused) show}} if showpage"
        )),
        0,
    )
}

#[test]
fn pages_join_while_the_document_is_open() {
    let mut source = PostScript::open(
        format!("%!PS\n5 {{ {PAGE} showpage 50000 {{1 pop}} repeat }} repeat").as_bytes(),
        false,
        Limits::default(),
    )
    .unwrap();
    assert_eq!(source.count(), 1, "the first page does not wait");
    let mut counts = vec![1];
    while source.grow() == Growth::More {
        counts.push(source.count());
    }
    assert!(counts.is_sorted());
    assert_eq!(source.count(), 5);
    assert_eq!(source.format(), "PostScript");
    assert_eq!(source.grow(), Growth::Finished);
}

#[test]
fn a_picture_is_cropped_to_its_bounds() {
    let eps = b"%!PS-Adobe-3.0 EPSF-3.0\n%%BoundingBox: 100 200 151 231\n\
        %%HiResBoundingBox: 100.5 200.5 150.5 230.5\n%%EndComments\n\
        100.5 200.5 50 30 rectfill\n%%EOF";
    let mut file = comments::PREVIEW.to_vec();
    for number in [32, eps.len() as u32, 0, 0, 32 + eps.len() as u32, 4] {
        file.extend_from_slice(&number.to_le_bytes());
    }
    file.extend_from_slice(&[0xFF; 4]);
    file.extend_from_slice(eps);
    file.extend_from_slice(b"II*\0");
    for file in [&eps[..], &file] {
        assert!(is_postscript(file));
        let source = run_bytes(file, SHORT).unwrap();
        assert_eq!(source.format(), "Encapsulated PostScript");
        assert_eq!((source.count(), source.size(0)), (1, (50.0, 30.0)));
        let whole = crate::geometry::PixelRect {
            x: 0,
            y: 0,
            width: 50,
            height: 30,
        };
        let display = MadeDocument::new(source).unwrap().display(0).unwrap();
        let drawn = display.render(1.0, whole).unwrap();
        assert!(
            drawn
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[0] < 30)
        );
    }
}

#[test]
fn text_and_links_survive_an_export() {
    let source = run(&format!(
        "%!PS\n{PAGE}[/Dest /there /DEST pdfmark\n\
         [/Rect [72 690 172 720] /Subtype /Link /Dest /there /ANN pdfmark\n\
         [/Rect [0 0 9 9] /Action << /Subtype /URI /URI (http://a.example/) >> /ANN pdfmark\n\
         [/Title (Start) /Page 1 /OUT pdfmark [/Title (A name) /DOCINFO pdfmark showpage"
    ));
    assert_eq!(source.outline()[0].title, "Start");
    assert_eq!(source.properties().title, "A name");
    let copy = PdfDocument::from_bytes(&PageSource::pdf(&source, &[0]).unwrap()).unwrap();
    let copied = copy.load_page(0).unwrap();
    assert_eq!(copied.search("Before it", 4).unwrap().len(), 1);
    assert_eq!(copied.links().unwrap().count(), 2);
    let made = MadeDocument::new(source).unwrap();
    assert!(words(&made, 0).contains("Before it"));
    let links = made.links(0).unwrap();
    assert_eq!(links.len(), 2);
    assert!(matches!(links[0].target, LinkTarget::Page { index: 0, .. }));
    assert_eq!(links[1].target, LinkTarget::Uri("http://a.example/".into()));
}

#[test]
fn endless_programs_are_stopped_and_what_they_drew_is_kept() {
    for (endless, reason) in [
        ("{} loop", "too long"),
        ("{ {{} loop} stopped pop } loop", "too long"),
        ("/f {f} def f", "too long"),
        ("/f {f 1 pop} def f", "execstackoverflow"),
        ("/f {{f} stopped pop f} def f", ""),
        ("0 {1 add dup} loop", "stackoverflow"),
        ("{100 dict begin} loop", "stackoverflow"),
        ("{gsave} loop", ""),
        (
            "/a 1 array def a 0 a put a == a dup 0 get eq pop {} loop",
            "",
        ),
        ("{ 60000 string pop } loop", ""),
        ("/k {60000 array} def [ { k } loop", ""),
        ("0 1 1e9 cvi {dup 20 string cvs cvn exch def} for", ""),
        ("0 0 moveto {1 1 rlineto} loop", ""),
        ("{0 0 9 9 rectfill} loop", ""),
        ("erasepage {{showpage} loop} stopped", ""),
    ] {
        let start = Instant::now();
        let source = run(&format!("%!PS\n{PAGE}{endless}"));
        let format = source.format().to_owned();
        assert!(
            format.contains("stopped early") && format.contains(reason),
            "{endless}: {format}"
        );
        assert!(start.elapsed() < Duration::from_secs(12), "{endless}");
        if !endless.contains("erase") {
            assert!(text(source, 0).contains("Before it"), "{endless}");
        }
    }
}

#[test]
fn a_program_reaches_nothing_outside_itself() {
    let folder = std::env::temp_dir().join(format!("apochromatic-ps-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let secret = folder.join("secret.ps");
    std::fs::write(&secret, "72 500 moveto (SECRET) show").unwrap();
    let name = secret.display().to_string().replace('\\', "/");
    let new = folder.join("new").display().to_string().replace('\\', "/");
    for bad in [
        format!("({name}) (r) file 100 string readstring pop show"),
        format!("({name}) run"),
        format!("({name}) (r) file cvx exec"),
        format!("(%os%{name}) (r) file 100 string readstring pop show"),
        format!("({new}) (w) file dup (x) writestring closefile"),
        format!("({name}) deletefile"),
        format!("({name}) ({new}) renamefile"),
        format!("({name}) status {{pop pop pop pop}} {{stop}} ifelse"),
        "(PATH) getenv {show} {stop} ifelse".into(),
        "(%pipe%cmd) (r) file pop".into(),
        "(%stdin) (r) file read {pop} {stop} ifelse".into(),
        "<< /PermitFileReading [(*)] >> setuserparams stop".into(),
        format!("systemdict /.libfile known not {{stop}} if ({name}) .libfile not {{stop}} if"),
    ] {
        assert_eq!(attempt(&bad), "Before it refused", "{bad}");
    }
    let listed = attempt(
        &format!(
            "({}/*) {{show}} 100 string filenameforall",
            folder.display()
        )
        .replace('\\', "/"),
    );
    assert!(!listed.contains("secret"), "{listed}");
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1);
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn pictures_too_large_are_refused() {
    let jpeg = "<FFD8 FFC0 0011 08 FFFF FFFF 03 011100 021100 031100 FFDA 000C 03 0100 0200 0300 003F00 00 FFD9>";
    for bad in [
        "100000 100000 8 matrix {(x)} image".to_owned(),
        "60000 60000 true matrix {(x)} imagemask".to_owned(),
        "2000000000 1 8 matrix {(x)} false 3 colorimage".to_owned(),
        format!("{jpeg} /DCTDecode filter 10 string readstring pop pop"),
        "(x) << /Columns 2000000000 /K -1 >> /CCITTFaxDecode filter 10 string readstring"
            .to_owned(),
        "(x) /JBIG2Decode filter".to_owned(),
        "2000000000 array".to_owned(),
        "2000000000 string".to_owned(),
    ] {
        let start = Instant::now();
        let said = attempt(&format!("{bad} (went on) show"));
        assert!(said.ends_with("refused"), "{bad}: {said}");
        assert!(start.elapsed() < Duration::from_secs(2), "{bad}");
    }
}

#[test]
fn a_page_has_a_size_that_can_be_drawn() {
    let program = "%!PS\n[[1e9 1e9] [1e-9 5]] {<< /PageSize 3 -1 roll >> setpagedevice \
                   0 0 9 9 rectfill showpage} forall";
    let source = run(program);
    assert!(source.count() > 0);
    for page in 0..source.count() {
        let (width, height) = source.size(page);
        assert!((1.0..=14400.0).contains(&width) && (1.0..=14400.0).contains(&height));
    }
}

#[test]
fn closing_stops_the_program() {
    let source = PostScript::open(
        format!("%!PS\n{PAGE}showpage {{}} loop").as_bytes(),
        false,
        Limits::default(),
    )
    .unwrap();
    let PostScript {
        events, running, ..
    } = source;
    drop(running);
    let start = Instant::now();
    while !matches!(events.recv_timeout(PATIENCE).unwrap(), Event::End(_)) {}
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[test]
fn damage_does_no_harm() {
    let program = format!(
        "%!PS-Adobe-3.0\n%%BoundingBox: 0 0 200 200\n/f 5 dict def f begin /x {{2 mul}} def end\n\
         {PAGE}gsave 2 2 8 [2 0 0 2 0 0] {{<00FF7F20>}} image grestore\n\
         [/Rect [0 0 9 9] /Page 1 /Subtype /Link /ANN pdfmark\n\
         currentfile /ASCIIHexDecode filter /FlateDecode filter 9 string readstring\n\
         789C4B4C4A06000 24D0127> pop pop f /x get exec showpage"
    );
    let bytes = program.as_bytes();
    let tiny = Limits {
        page: Duration::from_millis(100),
        total: Duration::from_millis(200),
        ..SHORT
    };
    for at in (3..bytes.len()).step_by(11) {
        let _ = run_bytes(&bytes[..at], tiny);
        let mut flipped = bytes.to_vec();
        flipped[at] ^= 1 << (at % 8);
        let _ = run_bytes(&flipped, tiny);
    }
}
