//! Documents that the edit session builds, which the interaction and the visual tests share.

use f_office_editor::contract::{EditorCommand, EditorSession};

/// A document that `commands` of the edit session build from a blank one, in order.
pub fn built(commands: &[EditorCommand]) -> Vec<u8> {
    let mut session = EditorSession::blank().expect("a blank document");
    for command in commands {
        session
            .dispatch(command.clone())
            .unwrap_or_else(|refusal| panic!("the session runs {command:?}: {refusal}"));
    }
    session.to_docx_bytes().expect("a DOCX file")
}

/// The text of `text` as a command that types it.
pub fn typed(text: &str) -> EditorCommand {
    EditorCommand::InsertText(text.to_owned())
}

/// A text box of `text` in its line, 2 inches by 1, as the content of a run: the shape of
/// Word 2010 with the VML box that older readers take, each with its own namespaces.
#[allow(dead_code, reason = "the visual tests draw no text box")]
pub fn text_box(text: &str) -> String {
    let content = format!(
        r#"<w:txbxContent xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:txbxContent>"#
    );
    format!(
        concat!(
            r#"<mc:AlternateContent xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><mc:Choice Requires="wps">"#,
            r#"<w:drawing xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><wp:inline xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" distT="0" distB="0" distL="0" distR="0"><wp:extent cx="1828800" cy="914400"/><wp:docPr id="70" name="Text Box 70"/>"#,
            r#"<a:graphic xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main"><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1828800" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom><a:ln w="9525"><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln></wps:spPr><wps:txbx>{content}</wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:inline></w:drawing></mc:Choice>"#,
            r#"<mc:Fallback><w:pict xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:v="urn:schemas-microsoft-com:vml"><v:shape style="width:144pt;height:72pt"><v:textbox>{content}</v:textbox></v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#
        ),
        content = content
    )
}
