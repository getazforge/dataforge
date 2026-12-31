//! Reads the sheet of an XLSX file back, for the tests of what writes one.

use std::fs::File;
use std::io::Read;
use std::path::Path;

use roxmltree::Document;
use zip::ZipArchive;

fn part(archive: &mut ZipArchive<File>, name: &str) -> String {
    let mut text = String::new();
    let mut part = archive.by_name(name).expect(name);
    part.read_to_string(&mut text).expect("it is text");
    text
}

/// The sheet's name and its rows. A number is written bare, a date with its pattern after
/// a `|`, a text in quotes, and a cell that is not there as nothing.
pub fn read(path: &Path) -> (String, Vec<Vec<String>>) {
    let file = File::open(path).expect("the file opens");
    let mut archive = ZipArchive::new(file).expect("it is a zip");
    let book = part(&mut archive, "xl/workbook.xml");
    let styles = part(&mut archive, "xl/styles.xml");
    let sheet = part(&mut archive, "xl/worksheets/sheet1.xml");
    let parse = |text| Document::parse(text).expect("it is XML");
    let (book, styles, sheet) = (parse(&book), parse(&styles), parse(&sheet));

    let sheets: Vec<_> = book
        .descendants()
        .filter(|n| n.tag_name().name() == "sheet")
        .collect();
    assert_eq!(sheets.len(), 1);
    let name = sheets[0].attribute("name").expect("it has a name");

    let named = |node: &roxmltree::Node, name| node.tag_name().name() == name;
    let formats = styles.descendants().find(|n| named(n, "cellXfs"));
    let formats: Vec<_> = formats
        .expect("there are formats")
        .children()
        .filter(|n| n.is_element())
        .map(|format| {
            let id = format.attribute("numFmtId");
            let mut patterns = styles.descendants().filter(|n| named(n, "numFmt"));
            patterns
                .find(|n| n.attribute("numFmtId") == id)
                .and_then(|n| n.attribute("formatCode"))
        })
        .collect();

    let mut rows = Vec::new();
    for row in sheet.descendants().filter(|n| named(n, "row")) {
        let mut cells = Vec::new();
        for cell in row.children().filter(|n| named(n, "c")) {
            let place = cell.attribute("r").expect("it has a place");
            let column = usize::from(place.as_bytes()[0] - b'A');
            cells.resize(column, String::new());
            let text: String = cell
                .descendants()
                .filter(|n| n.is_text())
                .filter_map(|n| n.text())
                .collect();
            cells.push(match cell.attribute("t") {
                Some("inlineStr") => format!("{text:?}"),
                Some("b") => (text == "1").to_string(),
                None => match cell.attribute("s") {
                    Some(style) => {
                        let style: usize = style.parse().expect("it is a number");
                        format!("{text}|{}", formats[style].expect("it has a pattern"))
                    }
                    None => text,
                },
                Some(other) => panic!("{place} is of type {other}"),
            });
        }
        rows.push(cells);
    }
    (name.to_owned(), rows)
}
