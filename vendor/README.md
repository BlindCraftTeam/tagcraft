# Patched crates

These are the BlindCraft Launcher's patched AccessKit crates (its `vendor/` folder), with two more
changes for TagCraft in `accesskit_atspi_common`.

`accesskit_atspi_common` 0.21.2 from crates.io (MIT OR Apache-2.0, by the AccessKit authors), with
these changes in `src/node.rs`:

- A node's level is passed on to AT-SPI as the `level` attribute, so screen readers on Linux announce
  "heading level 2" and "tree level 1". Without it, Orca says only "heading". AccessKit counts levels
  from 0 and AT-SPI from 1, so 1 is added (TagCraft's change; the Windows adapter already adds 1 for
  UI Automation).
- A node's open or closed state (`expanded`) is passed on as AT-SPI's Expandable and Expanded states,
  so Orca says "expanded" or "collapsed" for tree items (TagCraft's change).
- A node's own size of set comes first, before its containers' (TagCraft's change, also made in
  `accesskit_windows`). Looking only at containers gives a tree item nested in another tree item the
  number of its parent's siblings, so NVDA said "1 of 1" for the first of nine tags.
- Labels are passed on as AT-SPI relations both ways: LabelledBy on a control, LabelFor on its label
  (TagCraft's change; upstream passes on only ControllerFor). Without LabelFor, Orca takes a visible
  label of three or more words for loose text and reads it in the dialog's name ("Embed Fonts dialog
  Search the installed fonts:").

Remove these patches once an AccessKit release does the same.

- A tree grid's rows are its tree items, one inside the other (`is_row_role` in `src/table_tree.rs`,
  and in `accesskit_windows`'s `src/table.rs`; TagCraft's change). Before, only `Row` nodes were rows,
  so a tree with columns, like TagCraft's Checker, was a table without cells. (On Linux the Checker's
  rows are now `Row` nodes whose first cell takes focus, because Orca's table commands start from the
  cell that has focus; Windows and the Mac still use this.)

In `accesskit_windows`, `src/node.rs` also gives a node's own size of set before its containers' (see
above), for UI Automation's SizeOfSet. A divider that takes a new value (`Role::Splitter` with
`SetValue`) says it can be set; AccessKit counts every one as read-only.

## accesskit_windows: UI Automation table patterns, and a tree item's size of set

`accesskit_windows` 0.35.3 from crates.io (MIT OR Apache-2.0, by the AccessKit authors), with UI
Automation's Grid, Table, GridItem and TableItem patterns added. Upstream 0.35.3 has none of them, so
NVDA and Narrator can't move through an AccessKit table by row and column (Ctrl+Alt+arrows) or say a
cell's headers ("row 3, column 2, Version").

What changed:

- `src/table.rs` (new): the table structure, read from `accesskit_consumer::NodeRef` through a
  `TableNode` extension trait. A table is a `Table`, `Grid`, `TreeGrid` or `ListGrid` node; its rows are
  `Row` nodes and its cells are `Cell`, `GridCell`, `ColumnHeader` and `RowHeader` nodes, looking through
  `RowGroup` and `GenericContainer` wrappers.
- `src/node.rs`: the four patterns in `GetPatternProvider` (the `patterns!` list), the providers on
  `PlatformNode`, and control types: a table's header row is Header, `ColumnHeader` and `RowHeader` are
  HeaderItem (upstream: DataItem). A table's Selection pattern lists its selected cells.
- `src/util.rs`: `RowOrColumnMajor` as a property value, and `saturating_i32`.
- `src/tests/table.rs` (new) and the tests at the end of `src/table.rs`.

Row convention: the leading rows made only of `ColumnHeader` cells are the table's header, not grid
rows. Grid.RowCount is `row_count` less those rows, and GridItem.Row is `row_index` less them. With the
header row at `row_index` 0 and data rows at 1..=N (`row_count` N + 1), RowCount is N and the row at
`row_index` 1 is grid row 0. Column headers are reached through Table.GetColumnHeaders and each cell's
TableItem.GetColumnHeaderItems (headers whose columns overlap the cell's `column_index` and
`column_span`); row headers likewise by rows.

Source of the approach: the patch set on AccessKit issue #29
(https://github.com/AccessKit/accesskit/issues/29,
https://gist.github.com/charlesjhlee/7c608375a2df156c88d33b92d655e055), files
`accesskit_windows.patch` and `accesskit_consumer/src/table.rs`, ported from AccessKit `main` to 0.35.3
with the consumer part moved into this crate. Its custom-action and heading-level parts are not
included. Remove this patch once an AccessKit release ships table patterns on Windows.

## AT-SPI Table and TableCell (`accesskit_atspi_common` 0.21.2 and `accesskit_unix` 0.24.2)

`accesskit_unix` is an unchanged copy of 0.24.2 from crates.io (MIT OR Apache-2.0, by the AccessKit
authors) apart from this patch. Both crates are patched together: if `accesskit_atspi_common` offered
the interfaces and `accesskit_unix` did not serve them, Orca would ask for an interface nobody answers.

What: AccessKit tables now offer `org.a11y.atspi.Table` (on `Table`, `Grid`, `TreeGrid` and `ListGrid`
nodes) and `org.a11y.atspi.TableCell` (on `Cell`, `GridCell`, `ColumnHeader` and `RowHeader` nodes inside
a `Row` of such a table). Rows and cells are found through `RowGroup` and `GenericContainer` wrappers.

- `accesskit_atspi_common/src/table_tree.rs`: table structure (rows, header rows, counts, cell lookup,
  header cells), as an extension trait on the consumer's `NodeRef`.
- `accesskit_atspi_common/src/table.rs`: the `PlatformNode` methods behind each D-Bus member, and tests.
- `accesskit_atspi_common/src/node.rs`, `lib.rs`, `adapter.rs`: the two interfaces are added to a node's
  interface set; `resolve_node` and a test-only `full_node_id` helper.
- `accesskit_unix/src/atspi/interfaces/table.rs`, `table_cell.rs`, `mod.rs`, `bus.rs`: the D-Bus
  interfaces, registered and unregistered with the others.

Why: without them Orca cannot move through an AccessKit table by row and column or speak column headers.

Row convention: AT-SPI counts data rows only. Leading rows made only of `ColumnHeader` cells are left
out of the row count and row numbers and are reached through `GetColumnHeader` and
`GetColumnHeaderCells`. A table with `row_count` 6 and its header row at `row_index` 0 has `NRows` 5, and
the data row with `row_index` 3 is AT-SPI row 2 (Orca: "row 3 of 5"). A header cell's `Position` row is
-1. Cells take their row from their own `row_index`, else from the parent `Row`'s `row_index`, else from
the row's place in the tree; columns from `column_index`, else from their place in the row. Spans
default to 1. Caption is a `Caption` child of the table if there is one, else the null object; Summary
is always the null object. Selection is read from `selected` on rows and data cells, so a table with
no selection answers empty lists and false; the Add/Remove selection methods return false.

Source of the approach: the AccessKit issue #29 patch set,
https://gist.github.com/charlesjhlee/7c608375a2df156c88d33b92d655e055 (`accesskit_consumer.patch`,
`accesskit_atspi_common.patch`, `accesskit_unix.patch`), adapted to these versions. Its consumer
helpers live inside `accesskit_atspi_common` here, so `accesskit_consumer` is not vendored. Its
custom-action and heading-level changes are not included.

Remove this patch, and the `accesskit_unix` copy, once an AccessKit release ships Table and TableCell.

## No "selection changed" for a list that has just appeared (`accesskit_atspi_common` and `accesskit_windows`)

Upstream sends "selection changed" (AT-SPI `object:selection-changed`; UI Automation
`SelectionItem_ElementSelected` and `IsSelected` changed) whenever a selected item is added, even
when its whole list was added in the same update. A list that has just appeared hasn't changed
its selection. Orca announced the selected tab of every new tab list (each time a page was shown
or a details panel closed), right after the control that had focus, so the person heard where
they were and then a tab they weren't on. Found with Orca 51.2's debug log, 2026-12-15.

- `accesskit_atspi_common/src/adapter.rs`, `emit_selection_changed`: skips containers in
  `added_nodes` (nodes added in this update), as it already skipped removed ones.
- `accesskit_windows/src/adapter.rs`: the change handler records the nodes added in this update
  (`added_nodes`, filled in `node_added`), and `enqueue_selection_changes` skips a container among
  them. Heard with NVDA on Windows 10, 2026-12-26: opening a dialog or the manual names no tab.

A selection that changes in a list that was already there is announced as before.

## Focus on a newly selected item is said once (`accesskit_windows`)

Upstream sends both a focus event and `SelectionItem_ElementSelected` when an item is selected as focus
moves to it (an arrow key on a tab). Narrator reads both, so it said every tab twice ("Content tab
item, 2 of 6, selected"). `src/adapter.rs` keeps the node focus moved to in the update
(`newly_focused`) and sends only the focus event for it, and for a tab that has focus already (a tab
can be selected in the update after focus came to it, and for one update two tabs can count as
selected); `IsSelected` changed is still sent.

## accesskit_macos: tree and heading levels, open and closed

`accesskit_macos` 0.27.2 from crates.io (MIT OR Apache-2.0, by the AccessKit authors), with these
changes for VoiceOver, all TagCraft's:

- `src/node.rs`: a tree item's number in its outline (`accessibilityIndex`, its position in set,
  counted from 0), its level (`accessibilityDisclosureLevel`, counted from 0) and whether it is open
  (`isAccessibilityDisclosed`); taking the selection off a tree item isn't a click on it; a
  heading's level as its value, counted from 1.
- `src/event.rs`: "row expanded" and "row collapsed" when a tree item opens or closes; "menu opened"
  and "menu closed" when a menu does, so VoiceOver says "Menu, 3 items".
- `src/node.rs`, `TablePart`: a table, its rows and its cells give macOS their size
  (`accessibilityRowCount`, `accessibilityColumnCount`), rows, column and row headers, each cell's
  place (`accessibilityRowIndexRange`, `accessibilityColumnIndexRange`) and the cell at a place
  (`accessibilityCellForColumn:row:`), so VoiceOver moves by row and column and says the headers. The
  structure comes from `src/table.rs`, the same as `accesskit_atspi_common`'s `table_tree.rs`. These
  methods are in a class of their own: with them in `PlatformNode`, VoiceOver no longer went into an
  outline, even though `isAccessibilitySelectorAllowed` refused them there.

Remove this patch once an AccessKit release does the same.

## A closed dialog could crash the app while a screen reader ran (`accesskit_windows`)

When an event is raised, UI Automation collects the properties each client asked to have cached with
it. If a provider answers `ProviderDescription` with an error, UI Automation stops there, leaves the
rest of its list unfilled and then clears all of it with `VariantClear`: an access violation in
`oleaut32.dll` whenever that memory held something. NVDA caches `ProviderDescription` with every event
(`baseCachePropertyIDs`), and upstream answers "element not available" for every property of a node
that's gone, which is always the case for the "window closed" event of a removed dialog.

- `src/node.rs`, `GetPropertyValue`: a node that's gone has an empty `ProviderDescription`, not an error.

Found 2026-12-25 with NVDA on Windows 10 from the crash's stack and Microsoft's symbols. Proved by
filling the free memory with bad values before each event: without the change the first closed dialog
crashes the app. Remove this once an AccessKit release does the same.

## Only the events a client listens for (`accesskit_windows`)

AccessKit pull request 917 (https://github.com/AccessKit/accesskit/pull/917, merged 2026-12-19), as
merged: `src/adapter.rs`, `src/context.rs`, `src/node.rs` and `src/util.rs`. Upstream 0.35.3 raises
every event and panics when an older Windows refuses a property it doesn't know (issue 912). Remove this
once an AccessKit release includes it.

# WordCraft's crates, for opening Word files

TagCraft makes a tagged PDF from a Word file (`src/word.rs`) with WordCraft's own code: its readers
of .docx and .doc files, its page layout and its PDF writer (https://github.com/storytold/wordcraft,
revision `71e02ef6`, with its libraries from https://github.com/storytold/craft-libs, revision
`c09cc994`; both MIT OR Apache-2.0, by the ArtCraft Team and the WordCraft contributors). Most of it
is used as it is, fetched by Cargo at those revisions (`Cargo.toml`). Six crates are kept here with
changes, each change marked `TagCraft:` in the code. Their licence texts are beside them
(`LICENSE-MIT`, `LICENSE-APACHE`), and none of the folders holds upstream's own test files.
`word-shapes` is TagCraft's own crate.

`wordcraft-licenses/` holds what every package of TagCraft carries for this code: WordCraft's and
craft-libs' MIT licence and `NOTICE` files as they are upstream, and the SIL Open Font License texts
of the fonts WordCraft's font crate builds into the program (Source Sans 3, Source Serif 4, Inter,
JetBrains Mono: its stand-ins for a font the computer lacks). Copy them anew with the crates. The
licences of `resvg` and `tiny-skia`, which draw SVG pictures for `src/wordsvg.rs`, are there too.

## wordcraft-pdf: the PDF writer, with the tags a screen reader needs

`wordcraft-pdf` 0.22.0 (`crates/pdf` of WordCraft). Upstream tags headings, paragraphs, tables, figures
and links. TagCraft's changes:

- **Lists:** list items that follow one another are an `L` of `LI`, each with its number or bullet in
  `Lbl` and its text in `LBody`; a list inside a list is inside the item it belongs to. A bullet
  drawn with a symbol font's private character reads as a bullet (`tags.rs`, `exporter.rs`,
  `exporter/draw.rs`).
- **Notes:** a footnote or endnote is a `Note` with its number in `Lbl`, and the number in the text is
  a `Reference` (`tags.rs`, `exporter/marks.rs`).
- **Equations:** an equation is a `Formula` whose alternative text is the equation in one line of
  mathematical signs, with no words, so it suits any language (`formula.rs`, `exporter/marks.rs`).
- **Glyphs without a character** (`exporter/text.rs`): one the layout can't name is U+FFFD, not a
  space, so that nothing takes it for the font's space.
- **Table rows set in from the table's edges:** the columns a row leaves empty before its first cell
  or after its last are counted to those cells' `ColSpan`, so every row has as many columns as the
  others (PDF/UA-1, 7.2); upstream left such a row shorter (`tags.rs`).
- **Table of contents:** `TOC` with a `TOCI` for each entry, its link inside; a tab's leader dots are
  an artifact (`tags.rs`, `exporter.rs`).
- **Languages:** the document's language, a paragraph's when all of it is in another one, and a `Span`
  with `Lang` round words in another one. Word's `x-none` is no language (`exporter.rs`,
  `exporter/marks.rs`). `names_a_language` is public for TagCraft.
- **A paragraph is one tag:** one that goes on over a page keeps its one entry, a link that goes on
  over a line is one `Link`, and a table's header row drawn again on a later page is an artifact
  (`exporter.rs`, `exporter/text.rs`).
- **Pictures:** one with no description gets none, so that the checker asks for it (upstream wrote a
  stand-in).
- **Form fields:** `export_with_fields` and `PdfOptions::form_fields` (`options.rs`, `export.rs`,
  `fields.rs`, `exporter/fields.rs`). Each legacy form field and content control is found on its
  line, a `Form` tag is left where it stands in its paragraph, what the field shows is drawn apart
  (an artifact of type Page) for TagCraft to move into the field's appearance, and the field is
  handed back with its kind, state, place on the page and the words that label it (the rules for
  those words are in `fields.rs`: `label`). `src/wordfields.rs` makes the PDF form fields.
- **Decimal tabs in cells:** a cell whose first tab stop is a decimal one has its text at it with no
  tab character, as Word does (`para/lines.rs`: `cell_decimal`), and a number stands at its
  language's own decimal point (`para/builder.rs`: `decimal_point`), not at the first comma.
- **Blank pages before odd and even sections:** the page Word adds has no header, footer or borders
  (`Page::blank`).
- **Full-width marks:** side by side they lose a blank half where the file asks (`w:characterSpacingControl`,
  `iJustification`; `para/grid.rs`: `compress_punctuation`), and a line starts with half an opening bracket
  (`w:topLinePunct`; `para/lines.rs`: `mark_openers`). Kana give up a
  sixteenth of their size, TagCraft's own measure as Word's is not published, on a justified line that
  then holds one character more (`para/lines.rs`: `mark_kana`).
- **Raised text:** makes no room in its line where the file says so (`w:noSpaceRaiseLower`).
- **MT Extra:** the marks MathType and Word's older Equation Editor set in this font are the
  characters they show (`src/symbols.rs` in the layout; the codes are the ones LibreOffice's
  `fontcvt.cxx` gives).
- **Letters a picture's font lacks:** text in a WMF or EMF picture goes on to a font that has the
  letter (`metafile_text_run`); one no font has is drawn as a shape, not as text.
- **Unknown character sets:** a Word 6.0/95 file whose head names no character set Word knows is
  read as Windows text (`word6.rs`), so its letters with accents are not lost. Upstream says Word
  itself shows none of them.
- **Dropped capitals:** the word a dropped letter starts is a `Span` that says the whole word
  (`exporter/marks.rs`: `mark_dropped_word`), so it is read as "Once", not "O nce".
- **Old font names:** text set in Times, Helvetica or Courier is drawn in Times New Roman, Arial or
  Courier New where the computer has that font and not the old one, as Word on Windows does
  (`old_font_names` in `src/export.rs`; upstream drew it in a built-in font there).
- **Narrow fonts:** Arial Narrow and Helvetica Narrow are drawn in a free font of the same widths
  where the computer has one (`TWIN_FONTS` in `src/export.rs`), else in Arial made as narrow as they
  are (`narrowed` in the layout's `src/para/chars.rs`); upstream drew them in Arial, a fifth wider.
- **Corners of lines:** pointed, round or cut off, as the shape says (`paint.rs`: `pdf_line_join`).
- **Characters no font has:** drawn as a box, not as text, with the character said for it
  (`exporter/text.rs`: `drawn_glyphs`); upstream wrote a glyph that stands for no character, which
  PDF/UA does not allow.
- **Notes with a list or a table:** all of a footnote's paragraphs, lists and tables are inside its one
  `Note` tag (`src/tags.rs`).
- **Fonts installed in part:** where a computer has the bold and italic Cambria or Calibri but not the
  regular one, regular text is drawn in Caladea or Carlito (`PART_FONTS` in `src/export.rs`);
  upstream drew it in the bold face.
- **Carlito and Caladea built in** (`fonts/`, `built_in_twins` in `src/export.rs`): Calibri and Cambria
  are drawn in them where the computer has neither the font nor its twin, so lines break where they
  do in Word. Both are the files LibreOffice ships (Carlito 1.103, Caladea 1.002), unchanged.
- **Macintosh pictures** (`src/picture.rs`): PICT pictures, as Word for the Macintosh kept them, are
  drawn.
- **Made in:** the PDF names TagCraft as the program it was made in and by (`src/metadata.rs`;
  upstream: WordCraft).
- **Replaced fonts:** `export_with_fields` also hands back the fonts the document asks for that the
  computer lacks (`ReplacedFont` in `export.rs`): the font drawn instead, whether the two measure
  alike (also in charts, diagrams, pictures, watermarks and equations:
  `drawn_instead` in the layout's `src/substituted.rs`), and the publisher's page for a font given away, all from WordCraft's layout and font
  library. With them come the characters no font here has (the layout's `missing_glyphs`). Those are
  drawn as boxes with their text in `/ActualText` and a space for each under it (`drawn_glyphs` in
  `src/exporter/text.rs`), since readers pass over a shape that has no text.
- Upstream's test files (`src/tests.rs`, `src/fill_alpha_tests.rs`) are not here; the tests in the
  changed files are.

## craft-doc-binary: the reader of Word 97-2003 files

`craft-doc-binary` 0.1.0 (`crates/doc-binary` of craft-libs), patched in for every crate that uses it
(`[patch]` in `Cargo.toml`). Upstream reads text, formatting, tables, pictures, notes and fields.
TagCraft's changes:

- **Form fields** (`src/formfield.rs`, `src/lib.rs`): a legacy form field's data ([MS-DOC] FFData:
  kind, name, help and status text, default, state, list entries, check box size) is read and handed
  on as the `w:ffData` a .docx would hold, so both kinds of file go the same way from there. A field
  whose data can't be read is still a field, a check box not ticked. Word 6.0/95 keeps the same things
  in an older order, which LibreOffice's reader shows (`parse_old`).
- **Master documents** (`src/notes.rs` `with_parts`, `src/fib.rs`): the place of each part that is a file
  of its own (PlcfWKB, with the names in SttbFnm) is a bookmark named `tagcraft:part:` and the file's
  path. `craft-docx` marks the places of `w:subDoc` so too, in .docx and Word 2003 XML, and TagCraft puts
  the files in (`src/wordparts.rs`).
- **Languages** (`src/lang.rs`, `src/fmt.rs`, `src/word6.rs`, `src/lib.rs`): the language of each run
  (`sprmCRgLid0`, `sprmCRgLid1`, their Word 97 forms, East Asian and right-to-left ones, and Word 6's),
  the default language from the Normal style, and from the file's header when no style names one.
- **Notes** (`src/lib.rs`): a note's own number at the start of the note is a note reference to
  itself, as in a .docx, so the PDF writer makes it the note's label.
- **East Asian text in Word 6.0 and Word 95 files** (`src/piece.rs`, `src/word6.rs`): upstream refused
  a file with any text in a Japanese, Chinese or Korean code page (932, 936, 949, 950), also when that
  text was plain ASCII. A lead and a trail byte are now read as one character over two CPs (each byte
  is a CP in these files), with `encoding_rs`, and the name of a font with such a charset is read in
  its code page. Text stored as 16-bit units (the header's `fExtChar`) is read as upstream reads it.
- **Word 6.0 and Word 95** (`src/word6.rs`, `src/word6/`): upstream read the text, its formatting, the
  tables and the styles. Sections (page size, margins, columns, headers and footers), notes,
  numbering, borders, shading, tab stops, pictures, drawn objects and text boxes, bookmarks and
  protection with a password are read too.
- **The document's own settings** (`src/dop.rs`): facing pages, tab stops, hyphenation, widow control,
  how notes are numbered and placed, how the space between paragraphs is counted, whether the
  paragraph mark after a page break goes on the next page (as it always did before Word 2007), pages
  that are halves of a sheet (a booklet, two pages on a sheet), columns left as they fill, which
  characters no Chinese or Japanese line starts or ends with, no space before a paragraph after a page
  break, and a hanging indent that is no tab stop.
- **Styles with the same name** (`src/stsh.rs`) are told apart; the second lost its formatting to the
  first.
- **Damaged tables** (`src/table.rs`, `mend_rows`): the rows of a table whose marks are missing or out
  of order are put together as Word shows them. An empty last line of a cell is kept, with its size.
- **Tables** (`src/table.rs`): each row's own cell edges are kept. The table's grid is every edge any
  row has (edges within 0.4 pt are one), each cell says how many grid columns it spans, a row that
  starts or ends inside the table says so, and the table is laid out with these widths as they are
  (upstream took the first row's widths for every row, which squashed forms made of rows with
  different cells). A narrower row of a centred table is centred. Cell definitions (`sprmTDefTable`'s TC80) give merged cells, vertical merges,
  vertical alignment, "no wrap" and each cell's borders; table borders, cell borders set later
  (`sprmTSetBrc`, `sprmTSetBrc80`, `sprmTBrc…Cv`) and cell margins (`sprmTCellPadding`,
  `sprmTCellPaddingDefault`, `sprmTDxaGapHalf`) are read, and so is which way a cell's text runs
  (the definition's `textFlow` and `sprmTTextFlow`) and a cell whose empty last paragraph takes no
  room (`fHideMark`).
- **Fields** (`src/fields.rs`, `src/lib.rs`): every kind of field by its name, nested ones too; a field
  is drawn in the formatting of its result (upstream: of the character before it).
- **Highlight** (`src/fmt.rs`): the colours are in the order of the file format's colour index
  (upstream's table gave other colours).
- **Drawn shapes** (`src/freeform.rs`, `src/officeart.rs`, `src/drawing.rs`): a freeform shape's
  points and segments ([MS-ODRAW] `pVertices`, `pSegmentInfo`, `shapePath`, `geoLeft` to
  `geoBottom`) are read, so logos and diagrams drawn in Word are in the PDF (upstream left freeforms
  out), and so are the formulas (`pGuides`) some of those points stand for. Curves and parts of
  ellipses (the escape segments) become short lines; a shape measured in units too small for the
  document model is brought to its scale; a shape with no outline is filled with its holes cut; a
  shape of more paths than the model's freeform keeps is several shapes. A freeform keeps its text. An array property whose
  size leaves out its six-byte header (Word writes both) is read at its true size. Word's
  ready-made shapes are drawn from their type and its adjust values, WordArt from its text; text
  margins, gradients, shadows, dashes, arrowheads and system colours are read. LibreOffice numbers
  its freeforms 0x0FFF; they are read like Word's.
- **Bookmarks** (`src/notes.rs`): each start is paired with the end its data names, so bookmarks that
  overlap keep their own ends (upstream paired them by order).
- **Metafiles** (`src/media.rs`, `fitted`): a Windows metafile that doesn't say how it is scaled is
  stretched to its frame, as Word draws it (it came out tiny in a corner).
- **Tables inside tables and tables with a place of their own** (`src/table.rs`): a table in a cell is
  a table there (nesting level codes, `sprmTPc` and its distances, or the frame Word 97 kept such a
  table in). Table styles are read with their parts (`src/tablestyle.rs`), and so are right-to-left
  tables, margins of single rows, the space between cells, and lines from corner to corner.
- **Formatting kept elsewhere** (`src/datafmt.rs`): paragraph and table codes that stand in the Data
  stream, and text whose formatting page the file does not list.
- **Fonts** (`src/fontkind.rs`): the kind of each font and its other name go to the layout, which draws
  a missing one by them. Western marks in the East Asian text of Word 6 files are in the font Word
  sets them in.
- **Pages** (`src/sections.rs`, `src/dop.rs`): a gutter at the top or on the right, page borders and what
  they are measured from.
- **Pictures** (`src/media.rs`, `src/drawing.rs`): the lines round a picture, a picture cut to a shape, a
  shape filled with a picture, a texture or a pattern, and pictures for bullets (`src/list.rs`).
- **Marks of any script** (`src/fmt.rs`, `sprmCIdctHint`) and the width a run or a cell's text fills
  (`sprmCFitText`, `sprmTFitText`): see `word-shapes`' `letters.rs`.
- **Renumbered character styles** (`src/lib.rs`, `sprmCIstdPermute`), as upstream reads paragraph styles'.
- **Horizontal rules, and shapes and WordArt that stand in the line** (`src/drawing.rs` `in_line`, `src/media.rs`):
  upstream showed only pictures there. WordArt has its own fill, line and shadow.
- **Dropped capitals** (`src/table.rs` `push_para`): the letters are put in front of the paragraph they start,
  as in a .docx file.
- **Styles that take their paragraphs out of a list** (`src/fmt.rs` `stylesheet`): list 0 in a style cancels the
  list of the style it is based on.
- **Lines and fades of drawings** (`src/officeart.rs`, `src/drawing.rs`): how a line's corners are drawn,
  and fades of many colours, running the way Word runs them.
- **The page's colour, fade, pattern or picture** (`src/drawing.rs`), where the file's settings show it.
- **Font names with a character set said twice** (`src/fontkind.rs` `plain_name`): "Arial CE CE" is Arial CE.
- **Damaged settings** (`src/dop.rs`): the layout options of a file whose tab distance can't be right are left
  alone.
- Some of upstream's own tests no longer describe the reader, on purpose: a field's formatting
  (`formatting_runs_break_where_the_chpx_changes`), what upstream refused or left unread in Word 6 files
  (`tests/word6.rs`: East Asian text, passwords, distributed text, double underline), and cell widths from the row's edges
  (`sprm_t_cell_width_twips_and_percentage`,
  `invalid_prop_rmark_flag_is_ignored_and_cell_width_override_keeps_old_edge_width`). Upstream's test
  files and its README's example are not here; the tests of the changed parts are.

- **Word 1 and Word 2** (`src/word2.rs`): upstream refused these files. Their text, its look, tables, notes
  and fields are read; the language of a Word 1 file is told from its country number.
- **Shapes in linked boxes, and boxes that grow** (`src/textbox.rs`, `src/drawing.rs`): text runs on from
  one linked box to the next, and a box set to fit its text is as high as the text (`fitted_size`).
- **Framed tables** (`src/table.rs`): a table old letters keep in a frame stands where the frame is.
- **Kept as the file has them**: the order shapes lie on each other, a table's gap at its side, the date
  and number formats of `src/datafmt.rs`, and rows and cells deleted with tracked changes, marked as such.

## craft-docx: the reader of .docx files

`craft-docx` 0.1.0 (`crates/docx` of craft-libs), patched in like the reader above. TagCraft's changes
(`src/read/story/drawing.rs`, `src/read/story/vml.rs`, `src/read/freeform.rs`, and the files named below):

- Every ready-made shape of DrawingML and VML is drawn as what it is, with its adjust values
  (upstream knew some kinds and drew the others as rectangles), and its text goes where the shape
  has room for it.
- Dashes, arrowheads, shadows and WordArt's bends in VML drawings are read.
- A drawn shape with holes has them, and its curves are made of smaller pieces.
- A VML shape drawn by its path has its arcs, ellipses, quadrants and quadratic curves (upstream drew
  them straight or left them out), the points its formulas (`v:f`) stand for, a path that only its
  shapetype gives, and its text inside its own outline (upstream: in a box).
- "Split apart page break and paragraph mark" (`src/read/meta.rs`) is read and noted for the layout,
  and so are the kinds and other names of fonts, and what page borders are measured from.
- Pictures keep the line round them and the shape they are cut to; shapes filled with a picture or a
  pattern have it; pictures for bullets (`src/read/styles.rs`) are read.
- The space between a table's cells and lines from corner to corner (`src/read/props.rs`), lines of
  several strokes and in relief, and a shape's double lines are read.
- The page's colour or picture is drawn only where the file's settings show it (`src/read/meta.rs`), as
  Word does.
- Space before and after a paragraph given in lines alone, marks of any script in the East Asian font
  (`w:hint`), a font's own digit and letter forms (`w14:numForm` and its like), and the width a run or
  a cell's text fills (`w:fitText`, `w:tcFitText`) are read (`src/read/props.rs`,
  `src/read/story/blocks.rs`).
- Booklets, two pages on a sheet, columns left as they fill, the characters no Chinese or Japanese line
  starts or ends with, and two of older Words' ways of laying out (`w:suppressSpBfAfterPgBrk`,
  `w:noTabHangInd`) are noted for the layout (`src/read/meta.rs`).
- A picture's reflection is read.
- A table whose rows all say where they stand across the page (`w:jc` in `w:trPr`) stands there
  (`src/read/story/blocks.rs`), and a break that clears a picture says on which side.
- WordArt of Word before 2010 has its own fill, line and shadow (`src/read/story/vml.rs`).
- A file with no styles part is set in Calibri 11, single spaced (`src/read.rs`), as LibreOffice sets it;
  upstream set it as a new document of today's Word: Aptos 12 with space after each paragraph.
- What a shape leaves out of its line comes from the theme's line styles, with their width, dashes and
  corners, and its shadow from the theme's effects (`src/read/shape_style.rs` `line_of`, `effects_of`).
- The line round WordArt's letters keeps its fade, dashes, corners and double lines
  (`src/read/wordart.rs` `edge`).
- SmartArt is read from the drawing Word saves with it, as a group of real shapes with their text, its
  bullets and numbers as lists (`src/read/story/locked_canvas.rs` `diagram`); upstream estimated the
  lines of its text and drew them as a picture. Word 2007 saves no drawing: `src/diagram/` then lays
  the diagram out by the layout, style and colours saved in the file, and only a file without a layout
  gets the nearest of eight plain ones (`src/smart_art.rs` `nearest`).
- A drawing canvas has its line and its colour, fade, pattern or picture (`src/read/story/drawing.rs`).
- The page's fade, pattern or picture, and those of VML shapes, are read (`src/read.rs`,
  `src/read/story/vml.rs`), and fades in VML run the way Word runs them.
- The marks for today's day, month and year (`w:dayShort` and its like, `src/read/story/runs.rs`) are
  date fields.

- **Charts** (`src/read/chart/`): upstream drew a few kinds simply. Every kind but a map is drawn, in the
  chart's own theme and style, with its 3-D view, axes, units, tables of data, trend lines, error bars,
  labels with their lines, legends, titles, shapes on top (`shapes.rs`) and its colours for each point
  (`varied.rs`).
  Shadows, glows, raised edges and pictures are drawn on flat and solid parts alike, and the letters of a
  chart have their shadow, glow, outline and fade behind and over the words (`film.rs`, `ink.rs`). TIFF
  pictures are read too (a feature of `image` in `Cargo.toml`). One of Word 2016's kinds is drawn too when
  the file has nothing beside it for older versions (`read/story/drawing.rs`).
- **SVG pictures** the file has no other copy of are kept (`svg_of` in `read/story/drawing.rs`), and
  TagCraft's `src/wordsvg.rs` draws them.
- **Codes and nested parts** (`src/read/story/`): runs inside runs and tables inside paragraphs, as some
  programs write them, lose no words; field results may flow over lines and hold mixed looks.
- **Form controls**: those of the Control Toolbox (ActiveX, read with `craft-cfb`) come as controls
  (`word-shapes`' `controls.rs`), and a control filled from the file's own data shows that data
  (`src/read/bound.rs`).
- **Parts of other kinds** (`src/read/chunk.rs`): rich text, web pages and Word files put into the document
  (`w:altChunk`) are read with WordCraft's `wordcraft-formats`.
- **Styles as Word applies them**: bold, italic and their like asked for by two styles cancel out
  (`src/read/toggles.rs`), frames and floating objects take what their style says and Word's own
  defaults for the rest, a style may set some of the cell margins, and a row its own (`src/read/props.rs`).
- **Smaller ones**: linked text boxes in VML, the scale of a locked canvas, "no colour" that hides a style's
  colour, boxes set not to wrap (`word-shapes`' `unwrapped.rs`), charts and pictures inside groups with
  their descriptions, default tab stops of nothing and over 16 bits, a line height below zero as an exact
  one, and spacing in lines, none included.

## wordcraft-fonts: the fonts

`wordcraft-fonts` 0.22.0 (`crates/fonts` of WordCraft, with the built-in fonts it holds in `assets/`),
patched in for every crate that uses it. TagCraft's change:

- **The font of placeholders** (`src/fontdb/catalog.rs`): macOS comes with LastResort, a font that has
  every character there is and draws each as the sign of its block. It is left out. Upstream takes it
  for a character no other font has, and from then on for letters of other scripts too: Thai numbers
  were all drawn and read as the same one.

## wordcraft-layout: the page layout

`wordcraft-layout` 0.22.0 (`crates/layout` of WordCraft), patched in for every crate that uses it.
TagCraft's changes:

- **Ready-made shapes** (`src/display/objects.rs`, `src/display/paint.rs`): drawn from `word-shapes`, with
  true curves, lighter and darker sides, each kind of arrowhead, dashes, shadows and glow.
- **Page breaks** (`src/flow.rs`): an empty paragraph that ends a section right after a page break makes
  no page of its own, a paragraph that starts with a break stays with it, and a paragraph with only
  a bookmark in it is empty. Upstream made blank pages there that Word does not. Where the file asks
  for it (the readers' note `tagcraft:page-break-mark-apart`), the paragraph mark after a break is a
  line at the top of the next page.
- **Equations** (`src/math/`): a sign stretched to the height of what it holds (a root, a bracket, a
  sum) still says which character it is. Parts set on top of one another and a place moved along the
  line, which only an EQ field asks for, are drawn.
- **Numbers kept from Word 6** (`src/para/lines.rs`): their text stands where their room ends, or a
  little after a number too wide for it, whatever the tab stops (`word-shapes`' `numbers.rs`; upstream
  went on to the next tab stop). Both readers read that room.
- **Lines of a table** (`src/table.rs`): a line across a table lies below the edge between two rows, in
  the lower row's room, and the last one inside the last row; upstream centred them on the edge. A
  row's top lines make room for the whole row, one a cell says it does not have makes none, and
  neither does one that is the row above's. Measured in a PDF that Word made of one of the test files
  (the form PHS 398).
- **Cells that stand apart** (`src/table.rs`): the space between cells, each with its own borders inside
  the table's, and lines from corner to corner.
- **Borders** (`src/display/page.rs`, `word-shapes`' `lines.rs`): thick and thin lines side by side, lines in
  relief, the shadow of a bordered box, the line between paragraphs, and page borders measured from
  the text or the page, on all pages, the first, or all but the first (`src/headers.rs`). Borders made
  of Word's little pictures are drawn with TagCraft's own (`word-shapes`' `borderart.rs`): spread evenly,
  or, for patterns, joined and turned round the page.
- **A table with a place of its own that is taller than the page** (`src/table_flow.rs`) starts as far down
  as it is placed.
- **Pictures in groups** (`src/floats.rs`, `src/display/objects.rs`): cut to a shape or repeated as a
  texture; a group's description is said once. A picture for a bullet is drawn as high as its text.
- **A missing font** (`src/para/chars.rs`) is drawn in its other name, or in a font of its kind.
- **Chinese and Japanese lines** (`src/para/lines.rs`): a justified line is stretched between its characters
  (upstream: between words only, so it fell short of the margin), and a full stop or comma that does
  not fit stands past the margin, where the paragraph allows it. A line may start with a small kana or
  the prolonged sound mark, as in Word, unless the file asks for the strict rules or has a list of its
  own (`src/kinsoku.rs`; upstream always kept to the strict ones).
- **Text with a width of its own** (`src/para/paragraph.rs`, `fit_text`) is spread or narrowed to it.
- **Dropped capitals** (`src/para/paragraph.rs` `dropped_letters`): all the letters the file drops, as large as
  the file makes them. Upstream dropped one letter and sized it from its own size, so a file's 53 pt letter came
  out several times too large.
- **Breaks that clear a picture** (`src/para/lines.rs` `go_below`): the text after one goes on below the picture on
  the side it names.
- **Side headings** (`src/side_frames.rs`): a frame with no place down the page stands beside the paragraph after
  it, when that one leaves it room on its left.
- **WordArt of Word before 2010** (`src/wordart.rs`, `src/display/page.rs`): the letters fill the whole of their
  box, and bent letters turn with their box.
- **Shading and lines** (`src/table.rs`, `src/boxes.rs`): a row's shading does not cover the lines under the row
  above, and a paragraph's does not cover the words above it.
- **Fonts for Chinese, Japanese and Korean** (`src/para/eastern.rs`): text whose font is not on the computer is
  drawn in one made for its own language, with strokes like the missing font's; upstream took the first font with
  the characters, so Japanese could come out in a Korean one.
- **A table placed over text before it** (`src/table_flow.rs`): the text makes room for it, as it does for a
  picture.
- **Marks of any script and a font's own forms** (`src/letters.rs`, `src/para/builder.rs`).
- **Hyphenation** (`src/para/justify.rs` `has_rules`, `src/display/lines.rs`): a word in a language with
  no rules of its own is not broken (upstream broke it as English), and the hyphen of a broken word
  is drawn after the word, as a soft hyphen (upstream: before the line, as a plain one, so it was read
  in the wrong place). The PDF writer draws it from a second copy of the
  font (`wordcraft-pdf`'s `exporter.rs`, `soft_hyphen_font`), as a glyph can say only one character in a
  file, and `/ActualText` on so small a piece is read apart from its word by some readers. It stays in
  its word's link or language. The word lists are in
  `craft-i18n/` and `hyphenation/`, and are read in
  `src/para/hyphens.rs` itself: upstream's reader has room for 61 letters,
  and Ancient Greek has 159.
- **Layout settings of old files** (the readers' notes `tagcraft:...`, from `w:compat` or the `.doc`'s
  options): no room over the first line of a page or for an exact height under its last
  (`src/flow.rs`), exact heights with their room below the letters and spaces that go on to the next
  line (`src/para/lines.rs`), underlined spaces at a line's end, letter spacing in whole points, a
  paragraph's side borders changing places on odd pages, borders that meet the page's own
  (`src/headers.rs`), and cells and text boxes set from the top.
- **Table styles over Normal** (`src/para/paragraph.rs`): where the file does not say
  `overrideTableStyleFontSizeAndJustification`, a table style's size and alignment (or the file's own
  default size) stand where Normal says 11 or 12 points, or left, as files from before Word 2010 had it.
- **The older layout settings** (`src/compat.rs` and where it is asked): those of `w:compat` and of a
  `.doc`'s options that change a finished page. The ones that only change printing, editing or mail
  merge do nothing here. `mwSmallCaps` and `wpJustification` go by the formulas of ECMA-376 Part 4
  §14.8.3.26 and §14.8.3.56; the spaces of a line filled wider give up half their width at most.
- **A chart over a chart** (`src/read/chart/overlay.rs` `frames_over`, `src/read/story/drawing.rs`
  `graphics_over` in `craft-docx`): charts and diagrams among the shapes laid over a chart,
  in groups too, four deep at most. Tables laid over one (`overlay_table.rs`): merged cells, rows as tall as their
  words, borders and fills.
- **Titles and legends of Office 2016's charts** (`newer.rs`) stand where their `pos` and `align` say.
- **Files saved as Strict Open XML** (`src/xml.rs` in `craft-docx`): their charts, SmartArt and locked canvases are
  read, and their percentages (`65%`) as those of any other file. Checked with 2,197 Word files drawn beside a Strict
  copy of each.
- **Maps** (`src/read/chart/geo.rs`, `map` in `newer.rs`, in `craft-docx`; needs `flate2`): a map chart is drawn from
  the outlines in its `cx:geoCache`, packed or not ([MS-ODRAWXML] 2.24.3.35 and on, Bing's point compression), in the
  file's projection, colours, labels and legend. Checked with a map Excel saved (LibreOffice's `regionMap.xlsx`), which
  has its continent as well as its countries: what the format leaves open (the projection, colours and lines of a file that gives none) is TagCraft's choice.
  A file without outlines gets those of `natural-earth/` (`world.rs`): the names of the data tell which
  regions are meant, and the file's view, or else where the data is, how much of the world is shown.
- **The measures of a chart** (`src/read/chart.rs`, `canvas.rs`, `plot.rs`, `stage.rs`, `labels.rs`, `polar.rs` in
  `craft-docx`) are those of PDFs and pictures made by Word: the room at its edges, the pitch and keys of its legend (a
  name goes on in more lines at a third of the width), the boxes of labels and the level end of their lines, the rows of
  a data table. A chart that names no style has the second, with a border; markers it doesn't name differ by series;
  shares of a pie add up to 100. An axis has at most ten steps of 1, 2 or 5, fewer when it is short, and ends 5% beyond
  the data (with depth: at the data); names under it turn by 45° and then 90° when they don't fit, and many days are
  labelled by the month.
- **Surfaces** (`surface.rs`, `space.rs` `lit`, `solid.rs` in `craft-docx`): each cell is folded along its higher diagonal
  and lit from above on the right, fitted to a picture of one made by Word; an axis the file has on the right stands there.
- **Chart styles** (`src/read/chart/style.rs` in `craft-docx`): the theme's fills, effects and line widths each of
  the 48 styles names (ECMA-376 Part 1, 21.2.3.46, tables 1 to 6).
- **Two cells that share a border** (`src/table.rs`): only the line Word would choose is drawn.
- **The page's background** (`src/display/page.rs`): fades, patterns and pictures, behind everything.
- **Corners of lines** (`Draw::Shape` and `Draw::Path` in `src/display.rs`): round, cut off or pointed.
- **Bent text**: every bend Word offers, with its underlines, and the line round letters with its own
  fade, dashes, corners and double lines (`src/wordart.rs`, `word-shapes`' `edge.rs`). Thick letters show
  their sides, raised ones light and shade, and the rim round them its colour.
- **Words in a group** (`src/floats.rs` `drawn_with_words`): each shape's words are drawn and read right
  after it, so a shape over them covers them; upstream drew all the words last.
- **Reflections of shapes** (`src/display/objects.rs` `reflection_draws`): the shape upside down below
  itself, fading. Text in the shape is not in it.
- **Text frames** (`src/flow.rs` `place_text_frame`, `src/boxes.rs` `layout_frame`): paragraphs that follow
  each other with the same frame are in one frame, one below the other. In the page's text, a frame
  anchored to the text or the margins is placed apart, on the page of the paragraph after it, and that
  paragraph goes around it or below it. Upstream left such a frame in the text at full width, and
  put the paragraphs of one frame in a header, a cell or at a place on the page on top of each other.

- **Measured in Word's own PDFs** (the VPAT 2.5 template and NCCIH's clinical research forms, each compared
  line by line with the PDF Word made of it):
  - **Lines of text** (`src/fontline.rs`): a font's height above and below the line is the one Windows uses,
    with the room between lines on top (Calibri, Candara, Consolas, Constantia, Palatino, Sylfaen).
  - **Rows over two pages** (`src/table.rs` `split_row_with`): the part left on a page ends right below what it
    keeps, no lower than the row's least height, with room for the line under it, and a row whose least height
    has no room moves on whole. A row kept with the next is one also when its first cell goes on from the row
    above (`src/table_flow.rs` `covered_keeps_next`).
    The same least height moves a row of a table in a cell on whole (`nested_keep_cut`), and a row whose
    paragraphs are all kept whole and with the next moves on whole too (`all_kept`); both as Word broke the test files.
  - **Raised and sunk lines, and text beside a cell's lines** (`src/table.rs`, `src/display/page.rs`): a light and a
    dark line side by side, and text that starts clear of a thick line.
  - **Space above** (`src/flow.rs`): a paragraph that starts with a page or column break keeps its space above in
    its new place (`over_break`), and an empty paragraph that closes a section takes its own space below off the
    space above the next one (`quiet_after`).
  - **An empty paragraph that closes a section** on a full page stays there instead of taking a page of its own
    (`src/flow.rs` `place_para_alone`).
  - **Tab stops past the right indent** (`src/para/lines.rs` `tab`) that the paragraph sets itself, up to the margin,
    are kept.
  - **A list's number** (`src/para/lines.rs` `place_label`): `doNotUseIndentAsNumberingTabStop` gives up the hanging
    indent only when a tab stop is set further on.

- **Found with the page breaks Word saved in its own files** (LibreOffice's 2,511 test files, 153 of which
  have breaks to compare):
  - **Floating tables** (`src/table_flow.rs`): one that has no room goes on over the next pages from where it
    is placed (`place_floating_table`, `settle_split`, `TablePart`), with text beside its first part where
    the file asks (`src/compat.rs`), clear of other floating tables and shading. Before Word 2013's layout
    one placed on the page may use the bottom margin down to the footer's distance from the edge.
  - **Rows** (`src/table.rs`, `src/table_flow.rs`): a row short only of its bottom line splits; a merged cell's
    words go on with its rows (`part_items`, `Carried`, `grown_row`); heading rows no page holds are not
    repeated, and a heading is not left alone at a page's foot.
  - **Breaks and sections** (`src/pass.rs`, `src/flow.rs`): a page break that ends the file starts no page, one
    that starts it leaves the space above on the page before, and a section may start in the next column.
  - **Footnotes of two sections** share a page in files made for Word 2013 or later; in older files they do not
    (`pass.rs`).
  - **Spacing**: contextual spacing at a page's top, endnotes and their line kept together, footnotes under
    endnotes (`endnote_floor`), blank lines as tall as their letters.
  - **Hyphens** (`src/para/hyphens.rs`): none at a page's foot where the file's settings say so, and English
    words leave three letters.
  - **Headers** (`src/headers.rs`): text goes round a header's tables, and from Word 2013's layout on round its
    pictures and shapes; shapes in a header's cells stand where the file means.
  - **Objects in cells** (`src/ctx.rs` `Pin`, `src/boxes.rs`): one set off its cell stands on the page, or across
    where the page says; one that would run off the page's foot is moved up (`floats.rs` `on_page`).
  - **A character grid** (`src/para/grid.rs`): letters keep their own width; only the grid's own extra is added.
- **Text boxes** (`src/textbox.rs`): text runs on through linked boxes, also into a column of another width
  (`starts_at`, `goes_on`); the last line is shown when its letters fit (`line_shows`); boxes of turned text
  grow. Turned text in frames is turned.
- **Pictures that may not overlap** (`src/floats.rs`, `word-shapes`' `apart.rs`): one the file says may not lie
  over another goes down below those placed before it, as far as the page has room.
- **Tabs** (`src/para/lines.rs`): text after a tab past the margin stays on its line, a last tab with nothing
  after it makes no line before Word 2013's layout, and a decimal tab lines numbers up when a tab follows.
- **Numbers and dates**: the numbers of other scripts (`src/numbered.rs`, `word-shapes`' `spelled.rs`), and
  dates in the calendar and language the field asks for (`word-shapes`' `dates.rs`).
- **Deleted text** leaves no number, row, column or line behind; the empty look of a form control is drawn as
  Word prints it, and is not its value.

## word-shapes: Word's ready-made shapes

TagCraft's own crate (Apache License 2.0, like TagCraft). The outline of every shape Word offers, from
its name and adjust values (DrawingML) or its number (`.doc` and VML, `src/mso.rs`), with the room for
its text. The outlines come from craft-libs' `craft-drawingml`; `src/own.rs` draws the few that crate
only sketches. `src/guides.rs` works out the formulas of a hand-drawn shape's points, and
`src/pieces.rs` divides curves and arcs into short lines, both for the two readers. `src/numbers.rs` is how the readers
tell the layout of the room a number kept from Word 6 has, and of a picture for a bullet. The readers
keep a shape's name and values as a note the layout knows. `src/framed.rs` makes a picture with a line
or a shape of its own a group, `src/patterns.rs` draws Word's fill patterns, `src/capital.rs` puts dropped
letters in front of their paragraph, `src/art.rs` says how older WordArt looks, `src/lines.rs` holds the
kinds of lines the document model has no name for, and `src/letters.rs` what a run says of its letters.
`src/edge.rs` is the line round a shape or a letter: its fade, dashes, ends, corners and double lines;
`src/fades.rs` turns a fade's angle and shape into the ones Word draws. `src/relief.rs` makes the looks that
need dots: soft edges, inner and slanted shadows, the shadow and glow of a picture with clear parts, raised
edges, thickness, and shapes and pictures turned in space, those of older files' 3-D effects too; a shape
filled with a picture turns with it, and a drawing (WMF, EMF) has raised edges by its outline
(`src/dots.rs` measures how far each dot is from an edge). They are pictures laid behind or over the shape,
marked as decoration; the shape, its words and its description stay what they were.
Each of these passes through a part of the model that nothing else uses; the comments say which.

## krilla and craft-metafile

`krilla` is the PDF library WordCraft's writer uses, as craft-libs keeps it. TagCraft's change
(`src/text/cid.rs`): a glyph that only ever follows another of its cluster has its own place in the font's
character map, so joined letters of Hindi and Tamil and the parts of tall formula signs pass PDF/UA's
font rule. `craft-metafile` reads old drawings (WMF, EMF, EMF+). TagCraft's change (`src/emf.rs`,
`src/emfplus.rs`): what is drawn between two EMF+ comments keeps its own scale and is drawn.

## Moving to a newer WordCraft

To move to a newer WordCraft: change the revisions in `Cargo.toml` and in `vendor/wordcraft-pdf/Cargo.toml`
(they must be the same), copy the six crates anew and make the changes above again.
