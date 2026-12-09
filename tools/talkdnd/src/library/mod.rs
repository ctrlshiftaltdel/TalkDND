//! The book library: one folder per book under `Adventures/` and
//! `Rules/<edition>/`.
//!
//! ```text
//! Adventures/<slug>/<Original Name>.pdf   the player's own book (name kept)
//! Adventures/<slug>/index/                 pdf2md lookup index (one paged Markdown)
//! Adventures/<slug>/combat/                the adventure's combat data
//! Rules/<edition>/<slug>/<Original>.pdf
//! Rules/<edition>/<slug>/index/
//! ```
//!
//! `<slug>` is [`slug`] of the PDF file name without `.pdf`. Program data
//! (`Rules/chargen`, `Rules/combat`, `Rules/defaults`, `Rules/rulings*.md`) is
//! not a book and stays outside the book folders.
//!
//! The index folder holds exactly one Markdown edition, `<Stem>.pages.md`
//! (page anchors `<a id="pN"></a>`), plus `index.md`/`index.json`,
//! `manifest.json`, `headings.json`, `pages/` and `img/`. Older pdf2md
//! versions wrote the index to a hidden `.md/<Stem>/` folder next to the PDF
//! and also a page-less `<Stem>.md`; readers here still find the old layout
//! until [`tidy`] has moved it.
//!
//! [`tidy`] (run by `talkdnd start` and `talkdnd library tidy`) moves loose
//! PDFs and their existing index into the right folder. It never deletes a
//! book file: on a collision both copies stay and a warning is printed. The
//! only files it removes are the redundant page-less reader editions that
//! pdf2md derived from the paged Markdown.

use serde::{Deserialize, Serialize};

pub const INDEX_DIR: &str = "index";
pub const LEGACY_INDEX_DIR: &str = ".md";
pub const EDITIONS: [&str; 2] = ["2014", "2024"];
/// The three full rulebooks the v1.2 full packs cover.
pub const BOOK_KINDS: [&str; 3] = ["phb", "dmg", "mm"];
/// Full-book pack files the player dropped here (`full-<edition>-<book>`).
pub const FULL_PACK_DIR: &str = "Rules/packs";

/// One book found under `Rules/<edition>/`, identified from its converted
/// front matter. The record never contains book text or an absolute path.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookRecord {
    #[serde(default)]
    pub edition: Option<String>,
    #[serde(default)]
    pub book: Option<String>,
    pub status: BookStatus,
    /// Index folder or book folder, relative to the play root, `/`-separated.
    pub source: String,
    /// `content` or `manual` (the player chose after an ambiguous scan).
    pub method: String,
    /// Short reason with counts/features only; never book prose.
    pub evidence: String,
    /// mtime+length of the converted Markdown, used only to avoid re-reading
    /// unchanged front matter. Never a PDF hash.
    #[serde(default)]
    pub stamp: String,
    /// Player-selectable candidates when the scan is ambiguous (`full-2014-phb`).
    #[serde(default)]
    pub candidates: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BookStatus {
    Identified,
    Ambiguous,
    #[default]
    Unknown,
    SrdOnly,
    MissingIndex,
}

/// How many PDF pages are read for the content signature. Front matter holds
/// the title page, copyright year and table of contents in the core books.
mod books;
mod discovery;
mod packs;
mod tidy;

#[cfg(test)]
mod tests;

pub use books::{
    book_kind, book_label, choose_book, is_page_marker, load_books, scan_and_register, scan_books,
};
pub use discovery::{
    adventure_folder_name, adventure_folders, adventure_indexes, adventure_pdfs, book_folders,
    book_indexes, category_indexes, index_stem, is_index_dir, is_pdf, key_rank, paged_markdown,
    read_text, rule_books, rule_indexes, slug, strip_page_markers, MOVES_FILE, RULES_PROGRAM_DIRS,
};
pub(crate) use packs::pack_value;
pub use packs::{
    pack_digest_line, pack_status, require_full_packs, sync_campaign_packs, PackState, PackStatus,
};
pub use tidy::{
    load_moves, merge_parts, pdf2md_busy, plan_repoint, repoint_text, save_text_files, tidy,
    MergeReport, Move, TidyReport,
};
