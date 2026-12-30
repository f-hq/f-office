//! `foffice new`: a blank document (**Blank document**) written to a new DOCX file.

use std::path::PathBuf;

use f_office::{BlankDocument, BlankError, blank_document};
use serde::Serialize;

use crate::Done;
use crate::args::NewArgs;
use crate::context::Context;
use crate::failure::{Choice, ErrorKind, Failure};
use crate::files::{check_new, write_new};
use crate::next::Next;
use crate::output::{Format, Notes, Out, escaped, stop_if_cancelled};

/// What `new` is asked for.
#[derive(Debug)]
pub(crate) struct NewRequest {
    /// The DOCX file to make.
    pub(crate) file: PathBuf,
    /// The page, its side and its margins. [`execute`] adds the language.
    pub(crate) options: BlankDocument,
    /// Whether to write over `file` when it exists.
    pub(crate) overwrite: bool,
}

impl NewRequest {
    /// The request of the arguments `args`.
    pub(crate) fn of_args(args: &NewArgs) -> Self {
        let mut options = BlankDocument::default();
        options.page = args.page.into();
        options.landscape = args.landscape;
        options.margins = args.margins;
        Self {
            file: args.file.clone(),
            options,
            overwrite: args.overwrite,
        }
    }
}

/// The reply of `new`.
#[derive(Debug, Serialize)]
#[cfg_attr(feature = "mcp", derive(schemars::JsonSchema))]
pub(crate) struct NewReply {
    /// The written file.
    pub(crate) file: PathBuf,
}

/// Runs `foffice new`.
///
/// # Errors
///
/// When [`execute`] fails.
pub(crate) fn run(args: &NewArgs, context: &Context, out: &mut Out<'_>) -> Result<(), Failure> {
    let done = execute(&NewRequest::of_args(args), context, out)?;
    print(&done.reply, out);
    if let Some(next) = &done.next {
        out.next(next.command_line());
    }
    Ok(())
}

/// Writes the blank document of `request` to its file, in the `language` that `--config` or a
/// `--set` gives. The language of the target's profile is that of the machine that F-Office was
/// measured on and not the caller's, so without one the document stays in English of the United
/// States.
///
/// # Errors
///
/// When the configuration cannot be read, the file lies outside the `--allow` folders or exists
/// without `overwrite`, the margins leave no room for text, or the file cannot be written. In each
/// case the call writes nothing.
pub(crate) fn execute(
    request: &NewRequest,
    context: &Context,
    notes: &mut dyn Notes,
) -> Result<Done<NewReply>, Failure> {
    let file = &request.file;
    context.files().check_allowed(file)?;
    check_new(context.files(), file, request.overwrite, Choice::File)?;
    let mut options = request.options;
    let layered = context.layered()?;
    if layered.set_by_user("language") {
        options.language = layered.configuration.language;
    }
    let docx = blank_document(&options).map_err(|error| match error {
        BlankError::Margins => Failure::new(ErrorKind::Usage, error.to_string()),
        _ => Failure::new(
            ErrorKind::OutputUnwritable,
            format!(
                "the new file cannot be made: {}",
                f_office::error_chain(&error)
            ),
        ),
    })?;
    stop_if_cancelled(notes)?;
    write_new(context.files(), file, &docx, Choice::File)?;
    Ok(Done {
        reply: NewReply { file: file.clone() },
        next: Some(Next::Read { file: file.clone() }),
    })
}

/// Writes the reply in the format of `out`.
fn print(reply: &NewReply, out: &mut Out<'_>) {
    match out.format {
        Format::Json => out.reply(reply),
        Format::Quiet => out.data(reply.file.display()),
        Format::Human => {
            let p = out.palette();
            out.data(p.success(reply.file.display()));
        }
        Format::Agent => {
            out.data("path");
            out.data(escaped(&reply.file.to_string_lossy()));
        }
    }
}
