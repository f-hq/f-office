//! The next step of a command (**Next step**): the call that its reply suggests next, with its
//! files, addresses and pages filled in, which each front end spells as its own call.

use std::num::NonZeroU32;
use std::path::{Path, PathBuf};

use serde_json::json;

use crate::args::PageRange;
use crate::output::shell_word;

/// A call that a reply suggests next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// List the blocks of `file`.
    Read {
        /// The DOCX file.
        file: PathBuf,
    },
    /// List the blocks of `file` with a line on the pages `pages`.
    ReadPages {
        /// The DOCX file.
        file: PathBuf,
        /// The pages.
        pages: PageRange,
    },
    /// Look at the pages `pages` of `file` as images.
    PageImages {
        /// The DOCX file.
        file: PathBuf,
        /// The pages.
        pages: PageRange,
    },
    /// Print the XML of the element at `at` of the part `part` of `file`.
    ReadElement {
        /// The DOCX file.
        file: PathBuf,
        /// The part.
        part: String,
        /// The path of the element.
        at: String,
    },
    /// Replace the node at `at` of the part `part` of `file` with a patch operation.
    ReplaceNode {
        /// The DOCX file.
        file: PathBuf,
        /// The part.
        part: String,
        /// The path of the node.
        at: String,
    },
    /// Make the same edits again and write them, after a dry run.
    Edit {
        /// The DOCX file.
        file: PathBuf,
        /// The edit list's file, when the call named one.
        list: Option<PathBuf>,
        /// The file to write, when the call named one.
        out: Option<PathBuf>,
    },
    /// Show the changed regions of the pages `pages` between `before` and `after`.
    Diff {
        /// The DOCX file before.
        before: PathBuf,
        /// The DOCX file after.
        after: PathBuf,
        /// The pages.
        pages: PageRange,
    },
    /// Compare again from the first page with a region that got no image.
    DiffRegions {
        /// The DOCX file before.
        before: PathBuf,
        /// The DOCX file after.
        after: PathBuf,
        /// The pages, from the first page with a region without an image.
        pages: PageRange,
        /// The folder of the region images, when the front end writes them to files.
        outdir: Option<PathBuf>,
        /// The resolution of the comparison.
        dpi: NonZeroU32,
        /// The most region images of one call.
        max_regions: usize,
        /// Whether the call writes over region images that the last call wrote.
        overwrite: bool,
    },
}

impl Next {
    /// The step as a `foffice` command.
    pub(crate) fn command_line(&self) -> String {
        match self {
            Self::Read { file } => format!("foffice read {}", shell_word(file)),
            Self::ReadPages { file, pages } => {
                format!("foffice read {} --pages {pages}", shell_word(file))
            }
            Self::PageImages { file, pages } => {
                format!(
                    "foffice convert {} --to png --pages {pages}",
                    shell_word(file)
                )
            }
            Self::ReadElement { file, part, at } => format!(
                "foffice read {} --part {} --at {}",
                shell_word(file),
                shell_word(Path::new(part)),
                shell_word(Path::new(at))
            ),
            Self::ReplaceNode { file, part, at } => format!(
                "foffice edit {} EDITS.json --out OUT.docx  # with {{\"op\": \"replace\", \"part\": \"{part}\", \"at\": \"{at}\", \"expect\": ..., \"value\": ...}}",
                shell_word(file)
            ),
            Self::Edit { file, list, out } => format!(
                "foffice edit {} {} --out {}",
                shell_word(file),
                list.as_deref()
                    .map_or_else(|| "EDITS.json".to_owned(), shell_word),
                out.as_deref()
                    .map_or_else(|| "OUT.docx".to_owned(), shell_word)
            ),
            Self::Diff {
                before,
                after,
                pages,
            } => format!(
                "foffice diff {} {} --pages {pages}",
                shell_word(before),
                shell_word(after)
            ),
            Self::DiffRegions {
                before,
                after,
                pages,
                outdir,
                dpi,
                max_regions,
                overwrite,
            } => format!(
                "foffice diff {} {} --pages {pages}{} --dpi {dpi} --max-regions {max_regions}{}",
                shell_word(before),
                shell_word(after),
                outdir.as_deref().map_or_else(String::new, |outdir| format!(
                    " --outdir {}",
                    shell_word(outdir)
                )),
                if *overwrite { " --overwrite" } else { "" }
            ),
        }
    }

    /// The step as a call of a tool of the MCP server, such as
    /// `convert {"file": "/abs/report.docx", "to": "png", "pages": {"first": 2, "last": 3}}`.
    pub(crate) fn tool_call(&self) -> String {
        match self {
            Self::Read { file } => format!("read {}", json!({"file": file})),
            Self::ReadPages { file, pages } => {
                format!("read {}", json!({"file": file, "pages": pages}))
            }
            Self::PageImages { file, pages } => {
                format!(
                    "convert {}",
                    json!({"file": file, "to": "png", "pages": pages})
                )
            }
            Self::ReadElement { file, part, at } => {
                format!("read {}", json!({"file": file, "part": part, "at": at}))
            }
            Self::ReplaceNode { file, part, at } => format!(
                "edit {{\"file\": {}, \"out\": \"OUT.docx\", \"edits\": [{{\"op\": \"replace\", \"part\": {}, \"at\": {}, \"expect\": ..., \"value\": ...}}]}}",
                json!(file),
                json!(part),
                json!(at)
            ),
            Self::Edit { file, out, .. } => format!(
                "edit {{\"file\": {}, \"out\": {}, \"edits\": the same edits}}",
                json!(file),
                out.as_ref()
                    .map_or_else(|| json!("OUT.docx"), |out| json!(out))
            ),
            Self::Diff {
                before,
                after,
                pages,
            } => format!(
                "diff {}",
                json!({"before": before, "after": after, "pages": pages})
            ),
            Self::DiffRegions {
                before,
                after,
                pages,
                dpi,
                max_regions,
                ..
            } => format!(
                "diff {}",
                json!({"before": before, "after": after, "pages": pages, "dpi": dpi, "max_regions": max_regions})
            ),
        }
    }
}
