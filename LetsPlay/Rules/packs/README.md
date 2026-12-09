# Content packs

This directory holds local content pack files used by the content loader.

- Do not commit full-book packs, book text, or scanned pages here. Full-book
  packs (`full-2014-*.pack.json`, `full-2024-*.pack.json`) are distributed as
  separate release artifacts and remain untracked on disk. Verify a downloaded
  pack directory with `bin/combat-sim content pack verify --lib <dir>`.
- Players still provide the matching PDFs under `../2014/` or `../2024/` for
  the unlock flow. The PDF is used to identify the book, not to check a hash.
- SRD-derived packs (`srd-*.pack.json`) may be kept under CC-BY-4.0 with
  attribution in `NOTICE`.
