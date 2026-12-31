//! The authors of a document's tracked changes and comments, numbered in the order in which a
//! target meets them, and the colors of their markup (`AuthorColors` and `MoveMarks` in
//! `src/quirks.rs`).

use std::collections::{HashMap, HashSet};

use f_office_opc::{Package, Relationship};
use f_office_xml::{Document, XmlPart};

use crate::ns::{self, R, W, W15};
use crate::params::{MOVE_COLOR, ORDERED_AUTHOR_COLORS, ORDERED_AUTHOR_FILLS};
use crate::parts::{PartTrees, Reading, part_tree};
use crate::source_tree::SourceTree;

/// The parts that name the authors of a document's markup, as a reading of them takes them: the
/// package that a document is read from, or the current version of its source.
pub(crate) trait AuthorParts {
    /// The tree of a part.
    type Tree: SourceTree;

    /// The name of the part that the main document's first relationship whose type ends in
    /// `suffix` names.
    fn by_type(&self, suffix: &str) -> Option<String>;

    /// The name of the part that the main document's relationship `id` names.
    fn by_id(&self, id: &str) -> Option<String>;

    /// Gives `visit` the main document's tree and its root, when it reads.
    fn main(&mut self, visit: &mut AuthorVisit<'_, Self::Tree>);

    /// Gives `visit` the tree of the part `name` and its root, when it reads.
    fn part(&mut self, name: &str, visit: &mut AuthorVisit<'_, Self::Tree>);

    /// [`Self::part`] for the people part, which no other reader reads.
    fn people(&mut self, name: &str, visit: &mut AuthorVisit<'_, Self::Tree>) {
        self.part(name, visit);
    }
}

/// What reads the authors of a part, from its tree and its root.
pub(crate) type AuthorVisit<'v, T> = dyn FnMut(&T, <T as SourceTree>::Node) + 'v;

/// The parts of a package as a reading of the document takes them, whose trees stay for the
/// readers of the parts.
struct PackageParts<'p> {
    package: &'p Package,
    trees: &'p mut PartTrees,
    main: &'p str,
    relationships: &'p [Relationship],
}

impl AuthorParts for PackageParts<'_> {
    type Tree = Document;

    fn by_type(&self, suffix: &str) -> Option<String> {
        Relationship::by_type(self.relationships, suffix).map(|rel| rel.target.clone())
    }

    fn by_id(&self, id: &str) -> Option<String> {
        Relationship::by_id(self.relationships, id).map(|rel| rel.target.clone())
    }

    fn main(&mut self, visit: &mut AuthorVisit<'_, Document>) {
        self.part(self.main, visit);
    }

    fn part(&mut self, name: &str, visit: &mut AuthorVisit<'_, Document>) {
        if let Some((doc, root)) = self.trees.tree(self.package, name) {
            visit(doc, *root);
        }
    }

    fn people(&mut self, name: &str, visit: &mut AuthorVisit<'_, Document>) {
        if let Some(Ok((doc, root))) = part_tree(self.package, name) {
            visit(&doc, root);
        }
    }
}

/// The authors of a document, each with its number from 0 in the order in which the target
/// meets them, and the author of each comment by the comment's ID (**Author order**).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct AuthorOrder {
    /// The number of each author.
    numbers: HashMap<String, usize>,
    /// The authors, each at its number.
    names: Vec<String>,
    /// The author of each comment, by the comment's `w:id`.
    comments: HashMap<String, String>,
}

impl AuthorOrder {
    /// Reads the authors of `package`, whose main document is the part `main` with the
    /// relationships `relationships`, in the order of [`Self::of`]. A part that does not read
    /// adds no author; its own reader warns of it. The trees of the parts that have a reader
    /// stay in `trees`, from which their readers take them; the people part, which no reader
    /// reads, is not kept.
    pub(crate) fn read(
        package: &Package,
        trees: &mut PartTrees,
        main: &str,
        relationships: &[Relationship],
    ) -> Self {
        Self::of(&mut PackageParts {
            package,
            trees,
            main,
            relationships,
        })
    }

    /// Reads the authors of `parts` in this order: each author that the people part names, in
    /// its order; the authors of the main document's tracked changes, in its order; those of the
    /// headers and footers that it names, in the order of its references to them; those of the
    /// comments part, the comments' authors with the authors of the changes in them; and those
    /// of the footnotes and of the endnotes.
    pub(crate) fn of<P: AuthorParts>(parts: &mut P) -> Self {
        let mut order = Self::default();
        if let Some(name) = parts.by_type(ns::REL_PEOPLE) {
            parts.people(&name, &mut |tree, root| order.meet_people(tree, root));
        }
        let mut stories = Vec::new();
        parts.main(&mut |tree, root| stories = order.meet_main(tree, root));
        let mut seen = HashSet::new();
        for name in stories
            .iter()
            .filter_map(|id| parts.by_id(id))
            .collect::<Vec<_>>()
        {
            if seen.insert(name.clone()) {
                parts.part(&name, &mut |tree, root| order.meet_changes(tree, root));
            }
        }
        if let Some(name) = parts.by_type(ns::REL_COMMENTS) {
            parts.part(&name, &mut |tree, root| order.meet_comments(tree, root));
        }
        for suffix in [ns::REL_FOOTNOTES, ns::REL_ENDNOTES] {
            if let Some(name) = parts.by_type(suffix) {
                parts.part(&name, &mut |tree, root| order.meet_changes(tree, root));
            }
        }
        order
    }

    /// The authors in their order.
    pub(crate) fn names(&self) -> &[String] {
        &self.names
    }

    /// The order once the document has the people part `people`: the authors that it names, in
    /// its order, then the other authors of this order.
    fn with_people(&self, people: &XmlPart) -> Self {
        let mut order = Self {
            comments: self.comments.clone(),
            ..Self::default()
        };
        if let Ok(root) = people.root_element() {
            order.meet_people(people, root);
        }
        for name in &self.names {
            order.meet(name);
        }
        order
    }

    /// Meets each author that the people part `tree`, of the root `root`, names, in its order.
    fn meet_people<T: SourceTree>(&mut self, tree: &T, root: T::Node) {
        for author in people_of(tree, root) {
            self.meet(author);
        }
    }

    /// Meets the authors of the main document `tree`, of the root `root`, in its order, and
    /// gives the relationship IDs of its references to headers and footers, in its order.
    fn meet_main<T: SourceTree>(&mut self, tree: &T, root: T::Node) -> Vec<String> {
        let mut stories = Vec::new();
        walk(tree, root, |node| {
            if tree.is(node, W, "headerReference") || tree.is(node, W, "footerReference") {
                stories.extend(tree.attribute(node, Some(R), "id").map(str::to_owned));
            } else {
                self.meet_change(tree, node);
            }
        });
        stories
    }

    /// Meets the authors of the changes of the part `tree`, of the root `root`, in its order.
    fn meet_changes<T: SourceTree>(&mut self, tree: &T, root: T::Node) {
        walk(tree, root, |node| self.meet_change(tree, node));
    }

    /// Meets the authors of the comments part `tree`, of the root `root`, in its order, and
    /// notes the author of each comment by its ID.
    fn meet_comments<T: SourceTree>(&mut self, tree: &T, root: T::Node) {
        walk(tree, root, |node| {
            if tree.is(node, W, "comment")
                && let (Some(id), Some(author)) = (
                    tree.attribute(node, Some(W), "id"),
                    tree.attribute(node, Some(W), "author"),
                )
            {
                self.comments.insert(id.to_owned(), author.to_owned());
            }
            self.meet_change(tree, node);
        });
    }

    /// Gives `author` the next number, unless it has one.
    fn meet(&mut self, author: &str) {
        if !self.numbers.contains_key(author) {
            self.numbers.insert(author.to_owned(), self.names.len());
            self.names.push(author.to_owned());
        }
    }

    /// Meets the author of the element `node` of `tree`, when it has one (`w:author`): a
    /// tracked change or a comment.
    fn meet_change<T: SourceTree>(&mut self, tree: &T, node: T::Node) {
        if let Some(author) = tree.attribute(node, Some(W), "author") {
            self.meet(author);
        }
    }

    /// The number of `author`, or for an author that no part names, the number after the last.
    pub(crate) fn number(&self, author: &str) -> usize {
        self.numbers
            .get(author)
            .copied()
            .unwrap_or(self.names.len())
    }
}

/// The authors that the people part `tree`, of the root `root`, names, in its order.
pub(crate) fn people_of<T: SourceTree>(tree: &T, root: T::Node) -> impl Iterator<Item = &str> {
    tree.element_children(root)
        .filter(|person| tree.is(*person, W15, "person"))
        .filter_map(|person| tree.attribute(person, Some(W15), "author"))
}

/// Calls `visit` on each element under `root` of `tree` and on `root`, in the order of the part.
fn walk<T: SourceTree>(tree: &T, root: T::Node, mut visit: impl FnMut(T::Node)) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        visit(node);
        let children = stack.len();
        stack.extend(tree.element_children(node));
        if let Some(added) = stack.get_mut(children..) {
            added.reverse();
        }
    }
}

/// The colors of an author's markup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AuthorMarkup {
    /// The color of its tracked changes and of the lines of its deleted cells' balloons.
    pub(crate) text: [u8; 3],
    /// The line of its comments' balloons and the brackets of their highlights.
    pub(crate) line: [u8; 3],
    /// The fill of its comments' balloons and of their highlights.
    pub(crate) fill: [u8; 3],
}

/// What a tracked change of inline content does to the runs that it holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InlineChange {
    /// An insertion (`w:ins`).
    Inserted,
    /// A deletion (`w:del`).
    Deleted,
    /// The text that a move took away (`w:moveFrom`).
    MovedAway,
    /// The text that a move put here (`w:moveTo`).
    MovedHere,
}

impl InlineChange {
    /// The change that an element of the local name `local` is, if it is one.
    pub(crate) fn of(local: &str) -> Option<Self> {
        match local {
            "ins" => Some(Self::Inserted),
            "del" => Some(Self::Deleted),
            "moveFrom" => Some(Self::MovedAway),
            "moveTo" => Some(Self::MovedHere),
            _ => None,
        }
    }

    /// Whether the change takes its text away from the document.
    pub(crate) const fn removed(self) -> bool {
        matches!(self, Self::Deleted | Self::MovedAway)
    }
}

/// The line that marks the runs of a tracked change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChangeLine {
    /// One line under the text.
    Under,
    /// One line through the text.
    Through,
    /// Two lines under the text.
    DoubleUnder,
    /// Two lines through the text.
    DoubleThrough,
}

impl ChangeLine {
    /// Whether the line marks removed text: text deleted or moved away, which a line goes
    /// through.
    pub(crate) const fn removes(self) -> bool {
        matches!(self, Self::Through | Self::DoubleThrough)
    }
}

/// The color and the line of the runs of a tracked change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ChangeMark {
    /// The color of the text and of its line.
    pub(crate) color: [u8; 3],
    /// The line.
    pub(crate) line: ChangeLine,
}

/// The markup colors of a document's authors on its target (**Author palette**): from the
/// document's author order, when the reader's settings read it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AuthorPalette {
    order: AuthorOrder,
}

impl AuthorPalette {
    /// The palette of the reading's settings for `package`, whose main document is the part
    /// `main` with the relationships `relationships`; the settings decide whether it reads the
    /// document's author order, whose trees stay in the reading's part trees for the part
    /// readers.
    pub(crate) fn read(
        package: &Package,
        (main, relationships): (&str, &[Relationship]),
        reading: &mut Reading<'_>,
    ) -> Self {
        let trees = &mut reading.trees;
        reading
            .settings
            .author_palette(|| AuthorOrder::read(package, trees, main, relationships))
    }

    /// The palette of a document of the author order `order`.
    pub(crate) const fn new(order: AuthorOrder) -> Self {
        Self { order }
    }

    /// The palette once the document has the people part `people`
    /// ([`AuthorOrder::with_people`]).
    pub(crate) fn with_people(&self, people: &XmlPart) -> Self {
        Self::new(self.order.with_people(people))
    }

    /// The colors of the markup of `author`: the color of `ORDERED_AUTHOR_COLORS` at the
    /// number that the document's author order gives the author marks its changes and lines its
    /// balloons, and the fill of `ORDERED_AUTHOR_FILLS` at that number fills them, from the
    /// first again after the last (`AuthorColors::InOrderMet`).
    pub(crate) fn markup(&self, author: &str) -> AuthorMarkup {
        // quirk: AuthorColors::InOrderMet (src/quirks.rs)
        let index = self.order.number(author) % ORDERED_AUTHOR_COLORS.len();
        let color = ORDERED_AUTHOR_COLORS
            .get(index)
            .copied()
            .unwrap_or_default();
        AuthorMarkup {
            text: color,
            line: color,
            fill: ORDERED_AUTHOR_FILLS.get(index).copied().unwrap_or_default(),
        }
    }

    /// The colors of the markup of the comment of the ID `id`, by its author.
    pub(crate) fn comment_markup(&self, id: &str) -> AuthorMarkup {
        self.markup(self.order.comments.get(id).map_or("", String::as_str))
    }

    /// The color and the line of the runs of the tracked change `change` by `author`: the
    /// author's color, a line through removed text and under added text. A move's text takes
    /// `MOVE_COLOR` with two lines through where it left and two lines under where it arrived
    /// (`MoveMarks::DoubleLinesInGreen`).
    pub(crate) fn change_mark(&self, change: InlineChange, author: &str) -> ChangeMark {
        match change {
            // quirk: MoveMarks::DoubleLinesInGreen (src/quirks.rs)
            InlineChange::MovedAway => ChangeMark {
                color: MOVE_COLOR,
                line: ChangeLine::DoubleThrough,
            },
            InlineChange::MovedHere => ChangeMark {
                color: MOVE_COLOR,
                line: ChangeLine::DoubleUnder,
            },
            _ => ChangeMark {
                color: self.markup(author).text,
                line: if change.removed() {
                    ChangeLine::Through
                } else {
                    ChangeLine::Under
                },
            },
        }
    }
}

#[cfg(test)]
mod tests;
