//! Tests of the MCP server (`foffice mcp`) through an MCP client in the same process, on the
//! generated documents and the test fonts. The central test compares each tool's reply with the
//! command line's JSON output for the same inputs, so that the two front ends do not drift apart.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use base64::Engine as _;
use rmcp::model::{
    CacheScope, CallToolRequestParams, CallToolResult, ClientConfig, ProtocolVersion,
    RequestMetaObject,
};
use rmcp::service::RunningService;
use rmcp::{ClientLifecycleMode, ClientServiceExt as _, RoleClient, ServiceExt as _};
use serde_json::{Value, json};

use super::{TEST_FONTS, foffice, paragraph, run_with, text, two_pages, write_docx};
use crate::Environment;
use crate::args::OutputKind;
use crate::context::{Context, GlobalOptions};
use crate::convert::{self, ConvertRequest};
use crate::mcp::Server;
use crate::output::Notes;
use crate::tools::{DocumentTool, ToolAccess};

/// A client of a server that runs in this process.
type Client = RunningService<RoleClient, ClientConfig>;

/// The context of a server with the test fonts and the `--allow` folders `allow`.
fn context(allow: &[&Path]) -> Context {
    let options = GlobalOptions {
        fonts: vec![PathBuf::from(TEST_FONTS)],
        no_system_fonts: true,
        allow: allow.iter().map(|folder| folder.to_path_buf()).collect(),
        ..GlobalOptions::default()
    };
    Context::new(options, &Environment::empty()).unwrap()
}

/// Starts a server of `context` and a client of it with the client configuration `client`, on
/// the protocol version 2026-07-28 unless `legacy`.
async fn connect(context: Context, legacy: bool) -> Client {
    let (server_end, client_end) = tokio::io::duplex(1 << 20);
    let server = Server::new(Arc::new(context)).unwrap();
    tokio::spawn(async move {
        if let Ok(running) = server.serve(server_end).await {
            let _ = running.waiting().await;
        }
    });
    if legacy {
        return ClientConfig::default()
            .with_protocol_version(ProtocolVersion::V_2025_11_25)
            .serve(client_end)
            .await
            .unwrap();
    }
    ClientConfig::default()
        .serve_with_lifecycle(
            client_end,
            ClientLifecycleMode::Discover {
                preferred_versions: vec![ProtocolVersion::V_2026_07_28],
            },
        )
        .await
        .unwrap()
}

/// Calls the tool `tool` with the arguments `arguments`, an object.
async fn call(client: &Client, tool: &str, arguments: Value) -> CallToolResult {
    let Value::Object(arguments) = arguments else {
        panic!("the arguments are not an object: {arguments}");
    };
    client
        .call_tool(CallToolRequestParams::new(tool.to_owned()).with_arguments(arguments))
        .await
        .unwrap()
}

/// The structured content of a successful result, without its warnings, after a check that the
/// first text block holds the same JSON.
#[track_caller]
fn reply(result: &CallToolResult) -> Value {
    assert_eq!(result.is_error, Some(false), "{:?}", result.content);
    let structured = result.structured_content.clone().unwrap();
    let first = result
        .content
        .first()
        .and_then(|block| block.as_text())
        .unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&first.text).unwrap(),
        structured
    );
    let mut reply = structured;
    let fields = reply.as_object_mut().unwrap();
    fields.remove("warnings").unwrap();
    fields.remove("next");
    fields.remove("images");
    reply
}

/// The one text block of a failed result.
#[track_caller]
fn error(result: &CallToolResult) -> String {
    assert_eq!(result.is_error, Some(true), "{:?}", result.content);
    assert!(result.structured_content.is_none());
    assert_eq!(result.content.len(), 1);
    result.content[0].as_text().unwrap().text.clone()
}

/// The JSON output of the command line for `args`.
#[track_caller]
fn command_line(args: &[&str]) -> Value {
    let mut all = args.to_vec();
    all.extend(["--format", "json"]);
    let ran = foffice(&all);
    assert!(ran.code <= 1, "{}", ran.stderr);
    serde_json::from_str(&ran.stdout).unwrap()
}

/// The document of two pages with another text on its second page.
fn two_pages_changed() -> String {
    two_pages().replace(
        &paragraph("<w:pageBreakBefore/>", "Second page"),
        &paragraph("<w:pageBreakBefore/>", "Second page, changed"),
    )
}

/// The names of the files in `folder`.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn lists_the_tools_with_their_hints_and_object_schemas() {
    let client = connect(context(&[]), false).await;
    let info = client.peer_info().unwrap();
    assert_eq!(info.protocol_version, ProtocolVersion::V_2026_07_28);
    let instructions = info.instructions.clone().unwrap();
    let tools = client.list_tools(None).await.unwrap();
    let names: Vec<&str> = tools.tools.iter().map(|tool| &*tool.name).collect();
    assert_eq!(
        names,
        [
            "check", "convert", "diff", "edit", "new", "read", "redline", "report"
        ]
    );
    for name in names {
        assert!(
            instructions.contains(name),
            "{name} is not in {instructions}"
        );
    }
    assert!(instructions.contains("The target is "), "{instructions}");
    assert_eq!(tools.ttl_ms, Some(86_400_000));
    assert_eq!(tools.cache_scope, Some(CacheScope::Public));
    for tool in &tools.tools {
        let schema = tool.output_schema.as_ref().unwrap();
        assert_eq!(schema.get("type"), Some(&json!("object")), "{}", tool.name);
        let hints = tool.annotations.as_ref().unwrap();
        let read_only = hints.read_only_hint.expect("readOnlyHint");
        let destructive = hints.destructive_hint.expect("destructiveHint");
        assert!(hints.idempotent_hint.is_some(), "{}", tool.name);
        assert!(hints.open_world_hint.is_some(), "{}", tool.name);

        let props = tool
            .input_schema
            .get("properties")
            .and_then(Value::as_object)
            .expect("tool input schema properties");
        let writes_files = props.contains_key("out") || props.contains_key("outdir");
        let can_overwrite = props.contains_key("overwrite");
        if read_only {
            assert!(!destructive, "{} is read-only yet destructive", tool.name);
            assert!(
                !writes_files && !can_overwrite,
                "{} is read-only yet accepts file-write parameters",
                tool.name
            );
        }
        if writes_files {
            assert!(
                !read_only,
                "{} accepts out/outdir yet declares readOnlyHint=true",
                tool.name
            );
        }
        if can_overwrite {
            assert!(
                destructive,
                "{} accepts overwrite yet declares destructiveHint=false",
                tool.name
            );
        }
    }
    let diff_tool = tools
        .tools
        .iter()
        .find(|tool| tool.name == "diff")
        .expect("diff tool");
    let diff_hints = diff_tool.annotations.as_ref().unwrap();
    assert_eq!(diff_hints.read_only_hint, Some(true));
    assert_eq!(diff_hints.destructive_hint, Some(false));
    assert_eq!(diff_hints.idempotent_hint, Some(true));
    assert_eq!(diff_hints.open_world_hint, Some(false));
    let discovered = client.discover(RequestMetaObject::default()).await.unwrap();
    assert_eq!(discovered.ttl_ms, 86_400_000);
    assert_eq!(discovered.cache_scope, CacheScope::Private);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn an_older_client_lists_and_calls_the_tools_with_their_schemas() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let client = connect(context(&[]), true).await;
    assert_eq!(
        client.peer_info().unwrap().protocol_version,
        ProtocolVersion::V_2025_11_25
    );
    let tools = client.list_tools(None).await.unwrap();
    assert_eq!(tools.ttl_ms, None);
    assert!(tools.tools.iter().all(|tool| tool.output_schema.is_some()));
    let read = call(&client, "read", json!({"file": text(&file)})).await;
    assert_eq!(reply(&read)["page_count"], 2);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn searches_a_part_as_the_command_line_does() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let file = text(&file);
    let client = connect(context(&[]), false).await;
    let search = ["--part", "word/document.xml", "--at", "w:document//w:p"];
    let found = call(
        &client,
        "read",
        json!({"file": file, "part": search[1], "at": search[3]}),
    )
    .await;
    assert_eq!(reply(&found)["nodes"].as_array().unwrap().len(), 4);
    assert_eq!(
        reply(&found),
        command_line(&[&["read", file][..], &search].concat())
    );
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn replies_as_the_command_line_does() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let changed = write_docx(dir.path(), "changed.docx", &two_pages_changed());
    let (file, changed) = (text(&file), text(&changed));
    let client = connect(context(&[]), false).await;

    let read = call(&client, "read", json!({"file": file})).await;
    assert_eq!(reply(&read), command_line(&["read", file]));
    // The next step is in the structured content, which some clients show alone.
    let next = read.structured_content.as_ref().unwrap()["next"]
        .as_str()
        .unwrap();
    assert!(next.starts_with("convert {\"file\":"), "{next}");
    assert!(next.contains("\"to\":\"png\""), "{next}");
    assert_eq!(read.content.len(), 1);
    let pages = call(
        &client,
        "read",
        json!({"file": file, "pages": {"first": 2, "last": 2}}),
    )
    .await;
    assert_eq!(reply(&pages), command_line(&["read", file, "--pages", "2"]));
    let at = call(&client, "read", json!({"file": file, "at": "t1"})).await;
    assert_eq!(reply(&at), command_line(&["read", file, "--at", "t1"]));

    let edits = json!([{"op": "replace", "at": "p3", "text": "Second", "value": "Next"}]);
    let list = dir.path().join("edits.json");
    std::fs::write(&list, edits.to_string()).unwrap();
    let dry = call(
        &client,
        "edit",
        json!({"file": file, "edits": edits, "dry_run": true}),
    )
    .await;
    assert_eq!(
        reply(&dry),
        command_line(&["edit", file, text(&list), "--dry-run"])
    );
    let out = dir.path().join("edited.docx");
    let edited = call(
        &client,
        "edit",
        json!({"file": file, "edits": edits, "out": text(&out)}),
    )
    .await;
    assert_eq!(reply(&edited)["file"], json!(text(&out)));
    assert!(out.is_file());
    let link = edited.content.last().unwrap().as_resource_link().unwrap();
    assert_eq!(link.uri, format!("file://{}", text(&out)));

    let check = call(&client, "check", json!({"file": file})).await;
    assert_eq!(reply(&check), command_line(&["check", file]));
    let next = check.structured_content.as_ref().unwrap()["next"]
        .as_str()
        .unwrap();
    assert!(next.starts_with("read {"), "{next}");
    assert!(next.contains(r#""part":"word/document.xml""#), "{next}");

    let diff = call(&client, "diff", json!({"before": file, "after": changed})).await;
    let regions = dir.path().join("regions");
    let mut expected = command_line(&["diff", file, changed, "--outdir", text(&regions)]);
    for region in expected["regions"].as_array_mut().unwrap() {
        region["image"] = Value::Null;
    }
    assert_eq!(reply(&diff), expected);
    let images = diff
        .content
        .iter()
        .filter(|block| block.as_image().is_some());
    assert_eq!(
        images.count(),
        expected["regions"].as_array().unwrap().len()
    );
    let labels: Vec<Value> = (expected["regions"].as_array().unwrap().iter())
        .map(|region| json!({"page": region["page"], "region": region["region"]}))
        .collect();
    assert_eq!(
        diff.structured_content.as_ref().unwrap()["images"],
        json!(labels)
    );

    let server_pdf = dir.path().join("server");
    let converted = call(
        &client,
        "convert",
        json!({"file": file, "to": "pdf", "outdir": text(&server_pdf)}),
    )
    .await;
    let line_pdf = dir.path().join("line");
    let expected = command_line(&["convert", file, "--to", "pdf", "--outdir", text(&line_pdf)]);
    assert_eq!(
        reply(&converted).to_string(),
        expected
            .to_string()
            .replace(text(&line_pdf), text(&server_pdf))
    );
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn makes_a_blank_file_as_the_command_line_does() {
    let dir = tempfile::tempdir().unwrap();
    let client = connect(context(&[]), false).await;
    let server_new = dir.path().join("server.docx");
    let made = call(
        &client,
        "new",
        json!({"file": text(&server_new), "page": "letter"}),
    )
    .await;
    let line_new = dir.path().join("line.docx");
    let expected = command_line(&["new", text(&line_new), "--page", "letter"]);
    assert_eq!(
        reply(&made).to_string(),
        expected
            .to_string()
            .replace(text(&line_new), text(&server_new))
    );
    assert_eq!(
        std::fs::read(&server_new).unwrap(),
        std::fs::read(&line_new).unwrap()
    );
    let link = made.content.last().unwrap().as_resource_link().unwrap();
    assert_eq!(link.uri, format!("file://{}", text(&server_new)));

    client.cancel().await.unwrap();
}

#[tokio::test]
async fn diff_stays_read_only_and_refuses_file_output_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let changed = write_docx(dir.path(), "changed.docx", &two_pages_changed());
    let (file, changed) = (text(&file), text(&changed));
    let client = connect(context(&[]), false).await;
    let outdir = dir.path().join("server");

    for (field, extra) in [
        (
            "outdir",
            json!({"before": file, "after": changed, "outdir": text(&outdir)}),
        ),
        (
            "overwrite",
            json!({"before": file, "after": changed, "overwrite": true}),
        ),
    ] {
        let message = error(&call(&client, "diff", extra).await);
        assert!(
            message.contains("unknown field") && message.contains(field),
            "expected unknown field `{field}`, got: {message}"
        );
    }
    assert!(!outdir.exists(), "diff must not create outdir");
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn draws_pages_as_images_in_the_result_without_an_output_folder() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let client = connect(context(&[]), false).await;
    let result = call(
        &client,
        "convert",
        json!({"file": text(&file), "to": "png", "dpi": 48}),
    )
    .await;
    let reply = reply(&result);
    assert_eq!(reply["page_count"], 2);
    assert_eq!(reply["files"], json!([]));
    let images: Vec<_> = (result.content.iter())
        .filter_map(|block| block.as_image())
        .collect();
    assert_eq!(images.len(), 2);
    assert_eq!(
        result.structured_content.as_ref().unwrap()["images"],
        json!([{"page": 1}, {"page": 2}])
    );
    for (image, page) in images.iter().zip(reply["pages"].as_array().unwrap()) {
        assert_eq!(image.mime_type, "image/png");
        let png = base64::engine::general_purpose::STANDARD
            .decode(&image.data)
            .unwrap();
        let decoder = png::Decoder::new(std::io::Cursor::new(png));
        let info = decoder.read_info().unwrap();
        assert_eq!(page["width_px"], info.info().width);
        assert_eq!(page["height_px"], info.info().height);
    }
    assert_eq!(names(dir.path()), ["doc.docx"]);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn refuses_page_images_past_the_limits_of_one_result() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let file = text(&file);
    let nine = write_docx(
        dir.path(),
        "nine.docx",
        &paragraph("<w:pageBreakBefore/>", "A page").repeat(9),
    );
    let nine = text(&nine);
    let client = connect(context(&[]), false).await;
    let cases = [
        (
            "convert",
            json!({"file": file, "to": "png", "pages": {"first": 3, "last": 3}}),
            "error[page-out-of-range]",
        ),
        (
            "convert",
            json!({"file": file, "to": "png", "pages": {"first": 1, "last": 9}}),
            "error[limit-exceeded]",
        ),
        (
            "convert",
            json!({"file": nine, "to": "png"}),
            "9 pages are more than the 8 page images of one result",
        ),
        (
            "convert",
            json!({"file": file, "to": "png", "dpi": 300}),
            "\"dpi\"",
        ),
    ];
    for (tool, arguments, part) in cases {
        let message = error(&call(&client, tool, arguments.clone()).await);
        assert!(message.contains(part), "{tool} {arguments}: {message}");
    }
    assert_eq!(names(dir.path()), ["doc.docx", "nine.docx"]);
    client.cancel().await.unwrap();
}

/// The width and the height of each image of a result, from its PNG file.
fn image_sizes(result: &CallToolResult) -> Vec<(u32, u32)> {
    (result.content.iter())
        .filter_map(|block| block.as_image())
        .map(|image| {
            let png = base64::engine::general_purpose::STANDARD
                .decode(&image.data)
                .unwrap();
            let decoder = png::Decoder::new(std::io::Cursor::new(png));
            let info = decoder.read_info().unwrap();
            (info.info().width, info.info().height)
        })
        .collect()
}

#[tokio::test]
async fn draws_a_region_of_one_page_at_a_higher_resolution() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let client = connect(context(&[]), false).await;
    let result = call(
        &client,
        "convert",
        json!({
            "file": text(&file), "to": "png", "pages": {"first": 2, "last": 2}, "dpi": 300,
            "region": {"left_pt": 72, "top_pt": 72, "width_pt": 144, "height_pt": 36}
        }),
    )
    .await;
    let shown = json!({"left_pt": 72.0, "top_pt": 72.0, "width_pt": 144.0, "height_pt": 36.0});
    assert_eq!(
        reply(&result)["pages"],
        json!([{"page": 2, "width_px": 600, "height_px": 150, "region": shown}])
    );
    assert_eq!(image_sizes(&result), [(600, 150)]);
    // At 72 pixels per inch a pixel is a point: the image shows the part of the box on the page,
    // from 0 to 20 points across, and from 0 to 11 points down, widened to whole pixels.
    let cut = call(
        &client,
        "convert",
        json!({
            "file": text(&file), "to": "png", "pages": {"first": 1, "last": 1}, "dpi": 72,
            "region": {"left_pt": -10, "top_pt": 0.5, "width_pt": 30, "height_pt": 10}
        }),
    )
    .await;
    assert_eq!(
        reply(&cut)["pages"][0]["region"],
        json!({"left_pt": 0.0, "top_pt": 0.0, "width_pt": 20.0, "height_pt": 11.0})
    );
    assert_eq!(image_sizes(&cut), [(20, 11)]);
    assert_eq!(names(dir.path()), ["doc.docx"]);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn refuses_a_region_that_is_not_one_box_on_one_page() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let (file, folder) = (text(&file), text(dir.path()));
    let outdir = dir.path().join("out");
    let outdir = text(&outdir);
    let client = connect(context(&[]), false).await;
    let first = json!({"first": 1, "last": 1});
    let region = json!({"left_pt": 72, "top_pt": 72, "width_pt": 144, "height_pt": 36});
    let cases = [
        (
            json!({"file": file, "to": "pdf", "outdir": outdir, "region": region}),
            "\"region\" is a part of a page image",
        ),
        (
            json!({"file": file, "to": "png", "region": region}),
            "give \"pages\" with one page",
        ),
        (
            json!({"file": file, "to": "png", "pages": {"first": 1, "last": 2}, "region": region}),
            "give \"pages\" with one page",
        ),
        (
            json!({"file": file, "to": "png", "pages": first, "dpi": 601, "region": region}),
            "\"dpi\"",
        ),
        (
            json!({"file": file, "to": "png", "pages": first, "region":
                {"left_pt": 72, "top_pt": 72, "width_pt": 0, "height_pt": 36}}),
            "is not a box",
        ),
        (
            json!({"file": file, "to": "png", "pages": first, "region":
                {"left_pt": 10000, "top_pt": 72, "width_pt": 144, "height_pt": 36}}),
            "lies outside page 1",
        ),
        (
            json!({"file": file, "to": "png", "pages": first, "dpi": 600, "region":
                {"left_pt": 0, "top_pt": 0, "width_pt": 612, "height_pt": 792}}),
            "error[limit-exceeded]",
        ),
        (
            json!({"file": folder, "to": "png", "outdir": outdir, "region": region}),
            "multiple inputs or a folder",
        ),
    ];
    for (arguments, part) in cases {
        let message = error(&call(&client, "convert", arguments.clone()).await);
        assert!(message.contains(part), "{arguments}: {message}");
    }
    assert_eq!(names(dir.path()), ["doc.docx"]);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn fails_with_a_tool_error_that_names_the_fix() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let file = text(&file);
    let client = connect(context(&[]), false).await;
    let missing = dir.path().join("missing.docx");
    let cases = [
        (
            "read",
            json!({"file": text(&missing)}),
            "error[input-unreadable]",
        ),
        (
            "read",
            json!({"file": file, "at": "p9"}),
            "error[address-not-found]",
        ),
        (
            "read",
            json!({"file": file, "part": "word/document.xml"}),
            "error[usage]",
        ),
        (
            "convert",
            json!({"file": file, "to": "pdf", "out": text(&dir.path().join("doc.txt"))}),
            "error[usage]",
        ),
        (
            "convert",
            json!({"file": file, "to": "pdf", "outdir": text(dir.path()), "dpi": 100}),
            "\"to\": \"png\"",
        ),
        ("convert", json!({"file": file, "to": "pdf"}), "\"outdir\""),
        (
            "edit",
            json!({"file": file, "edits": [], "out": text(&dir.path().join("x.txt"))}),
            "error[usage]",
        ),
        (
            "diff",
            json!({"before": file, "after": file, "max_regions": 21}),
            "error[limit-exceeded]",
        ),
        (
            "check",
            json!({"file": text(&missing)}),
            "error[input-unreadable]",
        ),
        (
            "new",
            json!({"file": text(&dir.path().join("new.txt"))}),
            "error[usage]",
        ),
        (
            "new",
            json!({"file": text(&dir.path().join("new.docx")), "margins": "12"}),
            "\"margins\": `12` is not a length",
        ),
        ("new", json!({"file": file}), "error[output-exists]"),
        ("read", json!({"file": 3}), "failed to deserialize"),
        (
            "read",
            json!({"file": file, "page": 1}),
            "failed to deserialize",
        ),
    ];
    for (tool, arguments, part) in cases {
        let message = error(&call(&client, tool, arguments.clone()).await);
        assert!(message.contains(part), "{tool} {arguments}: {message}");
    }
    let exists = dir.path().join("exists.pdf");
    std::fs::write(&exists, "").unwrap();
    let message = error(
        &call(
            &client,
            "convert",
            json!({"file": file, "to": "pdf", "out": text(&exists)}),
        )
        .await,
    );
    assert!(message.starts_with("error[output-exists]"), "{message}");
    assert!(message.contains("\"overwrite\": true"), "{message}");
    assert!(!message.contains("--overwrite"), "{message}");
    let unknown = client.call_tool(CallToolRequestParams::new("nope")).await;
    assert!(unknown.is_err());
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn makes_the_folder_of_an_output_in_the_allowed_folders() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let client = connect(context(&[dir.path()]), false).await;
    let edited = dir.path().join("out").join("edited.docx");
    let edits = json!([{"op": "replace", "at": "p1", "text": "Title", "value": "Heading"}]);
    let result = call(
        &client,
        "edit",
        json!({"file": text(&file), "out": text(&edited), "edits": edits}),
    )
    .await;
    reply(&result);
    assert!(edited.is_file());
    let blank = dir.path().join("new").join("blank.docx");
    reply(&call(&client, "new", json!({"file": text(&blank)})).await);
    assert!(blank.is_file());
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn keeps_every_path_in_the_allowed_folders() {
    let dir = tempfile::tempdir().unwrap();
    let inside = dir.path().join("inside");
    std::fs::create_dir(&inside).unwrap();
    let outside = write_docx(dir.path(), "outside.docx", &two_pages());
    let file = write_docx(&inside, "doc.docx", &two_pages());
    let link = inside.join("link.docx");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let image = dir.path().join("picture.png");
    std::fs::write(&image, "").unwrap();
    let client = connect(context(&[&inside]), false).await;
    let escape = format!("{}/new/../../escape.pdf", text(&inside));
    let cases = [
        ("read", json!({"file": text(&outside)})),
        ("new", json!({"file": text(&dir.path().join("new.docx"))})),
        ("read", json!({"file": text(&link)})),
        ("check", json!({"file": text(&outside)})),
        (
            "convert",
            json!({"file": text(&file), "to": "pdf", "out": escape}),
        ),
        (
            "convert",
            json!({"file": text(&file), "to": "pdf", "outdir": text(dir.path())}),
        ),
        (
            "diff",
            json!({"before": text(&file), "after": text(&outside)}),
        ),
        (
            "edit",
            json!({
                "file": text(&file),
                "out": text(&inside.join("new.docx")),
                "edits": [{"op": "add", "at": "p1", "pos": "after", "inline": {"file": text(&image), "descr": "A"}}],
            }),
        ),
    ];
    for (tool, arguments) in cases {
        let message = error(&call(&client, tool, arguments.clone()).await);
        assert!(
            message.starts_with("error[path-not-allowed]"),
            "{tool} {arguments}: {message}"
        );
    }
    let read = call(&client, "read", json!({"file": text(&file)})).await;
    assert_eq!(reply(&read)["page_count"], 2);
    assert_eq!(names(&inside), ["doc.docx", "link.docx"]);
    client.cancel().await.unwrap();
}

#[tokio::test]
async fn writes_two_files_into_one_folder_at_the_same_time() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let client = connect(context(&[]), false).await;
    let edits = json!([{"op": "replace", "at": "p3", "text": "Second", "value": "Next"}]);
    let first = dir.path().join("first.docx");
    let second = dir.path().join("second.docx");
    let (one, two) = tokio::join!(
        call(
            &client,
            "edit",
            json!({"file": text(&file), "edits": edits, "out": text(&first)}),
        ),
        call(
            &client,
            "edit",
            json!({"file": text(&file), "edits": edits, "out": text(&second)}),
        ),
    );
    assert_eq!(reply(&one)["written"], true);
    assert_eq!(reply(&two)["written"], true);
    assert_eq!(names(dir.path()), ["doc.docx", "first.docx", "second.docx"]);
    client.cancel().await.unwrap();
}

/// The body of tables nested `depth` deep, each of one cell, around a paragraph of one letter.
fn nested_tables(depth: usize) -> String {
    let mut body = String::from("<w:p><w:r><w:t>x</w:t></w:r></w:p>");
    for _ in 0..depth {
        body = format!(
            r#"<w:tbl><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid><w:tr><w:tc>{body}<w:p/></w:tc></w:tr></w:tbl>"#
        );
    }
    body + "<w:p/>"
}

/// The server's tools lay out the deepest nesting of tables that the reader takes, one table
/// deeper being refused, on the threads of the server's own runtime.
#[test]
fn converts_the_deepest_nesting_of_tables_that_the_reader_takes() {
    let dir = tempfile::tempdir().unwrap();
    let deepest = write_docx(dir.path(), "deepest.docx", &nested_tables(83));
    let deeper = write_docx(dir.path(), "deeper.docx", &nested_tables(84));
    let runtime = crate::mcp::runtime().unwrap();
    runtime.block_on(async {
        let client = connect(context(&[]), false).await;
        let converted = call(
            &client,
            "convert",
            json!({"file": text(&deepest), "to": "pdf", "outdir": text(dir.path())}),
        )
        .await;
        let converted = reply(&converted);
        assert_eq!(converted["page_count"], 1, "{converted}");
        let refused = call(
            &client,
            "convert",
            json!({"file": text(&deeper), "to": "pdf", "outdir": text(dir.path())}),
        )
        .await;
        assert!(error(&refused).contains("too deep"), "{}", error(&refused));
        client.cancel().await.unwrap();
    });
}

/// Notes that cancel the call after its first page.
#[derive(Default)]
struct CancelAfterFirstPage {
    /// The pages done.
    done: usize,
}

impl Notes for CancelAfterFirstPage {
    fn warning(&mut self, _kind: &str, _text: &dyn std::fmt::Display, _count: u32) {}

    fn progress(&mut self, done: usize, _total: usize) {
        self.done = done;
    }

    fn cancelled(&self) -> bool {
        self.done >= 1
    }
}

#[test]
fn a_cancelled_call_leaves_no_file() {
    let dir = tempfile::tempdir().unwrap();
    let file = write_docx(dir.path(), "doc.docx", &two_pages());
    let outdir = dir.path().join("pages");
    let request = ConvertRequest {
        file,
        to: OutputKind::Png,
        out: None,
        outdir: Some(outdir.clone()),
        pages: None,
        dpi: None,
        region: None,
        markup_mode: crate::args::MarkupArg::NoMarkup,
        overwrite: false,
    };
    let mut notes = CancelAfterFirstPage::default();
    let result = convert::execute(&request, &context(&[]), &mut notes);
    assert!(result.is_err());
    assert_eq!(notes.done, 1);
    assert!(names(&outdir).is_empty(), "{:?}", names(&outdir));
}

#[test]
fn refuses_a_format_before_it_reads_stdin() {
    let ran = foffice(&["mcp", "--format", "json"]);
    assert_eq!(ran.code, 2);
    assert!(ran.stdout.is_empty(), "{}", ran.stdout);
    assert!(
        ran.stderr
            .starts_with("error[usage]: --format does not apply to foffice mcp"),
        "{}",
        ran.stderr
    );
}

#[test]
fn fails_at_its_start_for_a_person_when_a_font_folder_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let missing = dir.path().join("missing");
    let agent = Environment {
        agent: true,
        ..Environment::empty()
    };
    let ran = run_with(
        &agent,
        &[
            "mcp",
            "--standalone",
            "--fonts",
            text(&missing),
            "--no-system-fonts",
        ],
    );
    assert_eq!(
        ran.code,
        crate::ErrorKind::FontFolder.code(),
        "{}",
        ran.stderr
    );
    assert!(ran.stdout.is_empty(), "{}", ran.stdout);
    assert!(
        ran.stderr.starts_with("error[font-folder]: "),
        "{}",
        ran.stderr
    );
}

#[test]
fn each_tool_of_the_server_says_what_it_does_to_its_file() {
    let mut listed: Vec<String> = (crate::mcp::tools().iter())
        .map(|tool| tool.name.to_string())
        .collect();
    listed.sort();
    let mut known: Vec<&str> = DocumentTool::ALL.iter().map(|tool| tool.name()).collect();
    known.sort_unstable();
    assert_eq!(listed, known);
}

/// What a call of the tool `tool` with `arguments`, a JSON object, does to its file.
fn access(tool: &str, arguments: Value) -> Result<ToolAccess, serde_json::Error> {
    let Value::Object(arguments) = arguments else {
        panic!("the arguments of a tool are an object");
    };
    DocumentTool::named(tool).unwrap().access(&arguments)
}

/// A call that writes `target`, with the block addresses `addresses`.
fn writes(target: &str, dry_run: bool, addresses: &[&str]) -> ToolAccess {
    ToolAccess::Writes {
        target: PathBuf::from(target),
        dry_run,
        addresses: addresses
            .iter()
            .map(|&address| address.to_owned())
            .collect(),
    }
}

#[test]
fn new_and_edit_write_their_file_and_name_each_edited_block_once() {
    let edits = json!([
        {"op": "replace", "at": "p2", "text": "a"},
        {"op": "remove", "at": "p2"},
        {"op": "add", "at": "w:document/w:body/w:p[1]", "xml": "<w:p/>"},
        {"op": "remove", "at": "t1/r2"},
    ]);
    let cases = [
        (
            "edit",
            json!({"file": "a.docx", "edits": edits, "out": "b.docx"}),
            writes("b.docx", false, &["p2", "t1/r2"]),
        ),
        (
            "edit",
            json!({"file": "a.docx", "edits": [], "dry_run": true}),
            writes("a.docx", true, &[]),
        ),
        (
            "new",
            json!({"file": "n.docx"}),
            writes("n.docx", false, &[]),
        ),
    ];
    for (tool, arguments, expected) in cases {
        assert_eq!(access(tool, arguments).unwrap(), expected, "{tool}");
    }
}

#[test]
fn the_other_tools_read_their_file_and_diff_names_none() {
    let read = |file: &str| ToolAccess::ReadOnly {
        file: Some(PathBuf::from(file)),
    };
    let cases = [
        ("read", json!({"file": "a.docx"}), read("a.docx")),
        ("check", json!({"file": "a.docx"}), read("a.docx")),
        ("report", json!({"file": "a.docx"}), read("a.docx")),
        (
            "convert",
            json!({"file": "a.docx", "to": "pdf"}),
            read("a.docx"),
        ),
        (
            "diff",
            json!({"before": "a.docx", "after": "b.docx"}),
            ToolAccess::ReadOnly { file: None },
        ),
    ];
    for (tool, arguments, expected) in cases {
        assert_eq!(access(tool, arguments).unwrap(), expected, "{tool}");
    }
}

#[test]
fn arguments_that_the_tool_refuses_give_no_access() {
    assert!(access("edit", json!({"file": "a.docx"})).is_err());
    assert!(access("new", json!({"file": "a.docx", "unknown": 1})).is_err());
    assert!(DocumentTool::named("status").is_none());
}
