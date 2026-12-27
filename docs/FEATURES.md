# TagCraft's features

Every command in TagCraft's window, where it is, and what else TagCraft can do. The manual
([MANUAL.md](MANUAL.md)) explains each one step by step.

## File menu

Open, Close, Save, Save as..., Undo, Product Information, License Information, Quit
(Ctrl+O, Ctrl+S, Ctrl+Shift+S, Ctrl+Z). Undo takes back up to 30 changes, each tool one change.

## Ribbon

| Tab | Group | Commands |
|---|---|---|
| Logical Structure | Tags & Roles | Rename Tags, Fix Roles, Apply Standard Tags, Delete Empty Tags |
| | Properties | Add Note IDs, Fix Placement |
| | Advanced | Remove broken MCRs, Repair Parent Keys, Remove Corrupt Elements, Rebuild Structural Parent Tree, Remove Logical Structure |
| Content | Content | Artifact non-tagged content, Remove Artifacts, Remove All Containers, Insert Spaces (four settings and a built-in space font), Flatten FormXObjects |
| | Recognition | Tag Text Automatically (headings, paragraphs, lists, tables with their header cells, links, and artifacts), OCR Text in Images |
| Font | Font | Embed Fonts (each font the pages use without carrying it, embedded from this computer's fonts: the font itself, or one you choose in its place, best fit first; Chinese, Japanese and Korean fonts too), Fix CID to GID Mapping, Fix Font Glyph Lists (removes a CIDSet or CharSet that doesn't match its embedded font), Edit Unicode Mapping (each font's character codes with the text they read as, to correct) |
| Extras | Metadata | Add PDF/UA identifier, Remove Suspect Flag, Flag as tagged |
| | Annotations | Tag Links, Set Contents key of Link annotations, Delete Non-Referenced Link Annotations |
| | Navigation | Add Bookmarks, Set Tab Order, Create Destinations, Reset Zooms, Add Links to Table of Content |
| | Accessibility Support Properties | Remove Language Assignments, Remove Alternate Descriptions, Remove Replacement Text, Remove Expansion Text |
| Viewer | Navigation | Previous, page number, Next (also Page Up / Page Down) |
| | Zoom | Zoom Out, Zoom In, Zoom (10–500 %, Fit Page, Fit Page Width), Page Width; 100 % shows one screen pixel per point of the page |
| | Tools | Tag Selection (draw a box: everything it touches), Table, Show tags on page |

**?** opens Help: the User Manual, Product Information and the sample document.

## Panels

- **Logical Structure Tree** (left): every tag with a framed icon and its type, "Marked
  Content (…)" rows with the page objects inside (quoted text, Path, Image), annotation rows;
  editing buttons (Insert, Delete, Up, Down, Indent, Outdent, Enclose), drag and drop, a
  right-click menu, and Search Tag at the bottom.
- **Properties**: type, title, ID, language, alternative, actual and expansion text,
  placement, writing mode, bounding box, table attributes, and problems with the tag in words.
- **Content**: every page's content as a list, to read, tag and make forms accessible from
  the keyboard (see below).
- **Settings**: title, language, and viewer options.
- **Checker**: PDF/UA, WCAG and Quality results as a tree with counts; PDF/UA, Quality, WCAG
  and With/Without Contrast; Refresh. Enter on a problem goes to the tag (or form field) it
  is about. The AI checks aren't included: they would send pages to an online service.
- **Rolemap** and **Destinations**.
- **Preview** (bottom): the document's text in the order a screen reader reads it.

## The Content list

- Each page's text (a line at a time, or a tagged paragraph at a time), pictures, form
  fields and drawn shapes, read with what they are, how they are tagged, how they look and
  where they are.
- Tag from the keyboard: 1 to 6 for headings, P, L (lists), F (figures, with alternative text
  asked for), A (artifacts), or any tag type with Enter. New tags go where they belong in
  reading order; content that runs onto the next page becomes one tag.
- Suggestions for untagged content (S accepts one), running headers and footers marked as
  artifacts on every page at once (Shift+A), OCR of pictures of text and unreadable text (O).
- Reading order as the file draws it, or top to bottom column by column.

## Forms

- Form fields in the Content list after the text that labels them: N names a field from what
  the form offers (a hybrid form's XFA part) or its label, and puts it in a Form tag; Name
  every field does a whole form; radio groups are named with their question.
- Forms made for printing: their blanks (underscores, lines, boxes, box characters) become
  fillable fields, or fields of a printed form, named from their labels.
- XFA forms are said plainly; a hybrid form can keep only its regular form.

## Accessibility

TagCraft itself works with Orca on Linux, NVDA and Narrator on Windows, and VoiceOver on macOS,
and fully from the keyboard. Its lists are trees and its tables are tables with column headers
for a screen reader. It follows the system's high contrast, dark mode, text size and font, and
keeps the window size chosen with Ctrl and plus. See
[ACCESSIBILITY.md](../ACCESSIBILITY.md).

## Other ways to work

- `tagcraft --check file.pdf` prints the checker's results in a terminal, for many files at
  once; `tagcraft --content file.pdf` prints the Content list.
- `tagcraft --mcp` is an MCP server, so AI assistants can check and fix PDFs with TagCraft's
  tools, tag content from the Content list and fix forms: see [MCP.md](MCP.md).
- The User Manual is inside the app (? → User Manual).

## Files and pages

- TagCraft opens and saves PDF files, writing tags, properties, the role map, metadata,
  bookmarks, annotations, form fields and fonts into them.
- Pages are drawn with TagCraft's own PDF renderer, so fonts on the page can look slightly
  different from other viewers. After a tool changes page content, the page updates straight
  away.
- TagCraft is open source under the Apache License 2.0 (see [LICENSE](../LICENSE)); it needs no
  licence key or sign-in.
