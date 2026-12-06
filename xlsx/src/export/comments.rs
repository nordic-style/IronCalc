//! Notes: one comments part and one VML drawing for every worksheet with
//! notes (ECMA-376-1:2016 section 18.7, comments, and Part 4 section 19.1,
//! the legacy VML shapes Excel needs to show them).

use ironcalc_base::expressions::utils::parse_reference_a1;
use ironcalc_base::types::Comment;

use super::{escape::escape_xml, xml_constants::XML_DECLARATION};

/// The run properties Excel gives the text of a note.
const RUN_PROPERTIES: &str =
    "<sz val=\"9\"/><color indexed=\"81\"/><rFont val=\"Tahoma\"/><family val=\"2\"/>";

/// `xl/commentsN.xml`: the authors and the notes of a worksheet. Like Excel,
/// a note with an author starts with the author's name in bold.
pub(crate) fn get_comments_xml(comments: &[Comment]) -> String {
    let mut authors: Vec<&str> = Vec::new();
    for comment in comments {
        if !authors.contains(&comment.author_name.as_str()) {
            authors.push(&comment.author_name);
        }
    }
    let authors_xml: String = authors
        .iter()
        .map(|author| format!("<author>{}</author>", escape_xml(author)))
        .collect();
    let comments_xml: String = comments
        .iter()
        .map(|comment| {
            let author_id = authors
                .iter()
                .position(|author| *author == comment.author_name)
                .unwrap_or(0);
            let (heading, text) = if comment.author_name.is_empty() {
                (String::new(), comment.text.clone())
            } else {
                (
                    format!(
                        "<r><rPr><b/>{RUN_PROPERTIES}</rPr><t>{}:</t></r>",
                        escape_xml(&comment.author_name)
                    ),
                    format!("\n{}", comment.text),
                )
            };
            format!(
                "<comment ref=\"{}\" authorId=\"{author_id}\"><text>{heading}<r><rPr>{RUN_PROPERTIES}</rPr><t xml:space=\"preserve\">{}</t></r></text></comment>",
                escape_xml(&comment.cell_ref),
                escape_xml(&text)
            )
        })
        .collect();
    format!(
        "{XML_DECLARATION}\n<comments xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><authors>{authors_xml}</authors><commentList>{comments_xml}</commentList></comments>"
    )
}

/// `xl/drawings/vmlDrawingN.vml`: a hidden note box beside the cell of every
/// note, where Excel shows it when the pointer is over the cell. `number`
/// is the drawing's number, which keeps the shape ids of the workbook apart.
pub(crate) fn get_vml_drawing_xml(comments: &[Comment], number: usize) -> String {
    let shapes: String = comments
        .iter()
        .enumerate()
        .filter_map(|(index, comment)| {
            let reference = parse_reference_a1(&comment.cell_ref)?;
            // Zero-based, as VML counts them
            let row = reference.row - 1;
            let column = reference.column - 1;
            let top = (row - 1).max(0);
            Some(format!(
                "<v:shape id=\"_x0000_s{id}\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:59.25pt;margin-top:1.5pt;width:108pt;height:59.25pt;z-index:{z};visibility:hidden\" fillcolor=\"#ffffe1\" o:insetmode=\"auto\">\
<v:fill color2=\"#ffffe1\"/><v:shadow on=\"t\" color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/>\
<v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"></div></v:textbox>\
<x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/>\
<x:Anchor>{left}, 15, {top}, 10, {right}, 15, {bottom}, 4</x:Anchor><x:AutoFill>False</x:AutoFill>\
<x:Row>{row}</x:Row><x:Column>{column}</x:Column></x:ClientData></v:shape>",
                id = 1024 * number + index + 1,
                z = index + 1,
                left = column + 1,
                right = column + 3,
                bottom = top + 4,
            ))
        })
        .collect();
    format!(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\">\
<o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"{number}\"/></o:shapelayout>\
<v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\" path=\"m,l,21600r21600,l21600,xe\">\
<v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype>\
{shapes}</xml>"
    )
}
