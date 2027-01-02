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

## Word files

- Open takes Word files as well as PDFs: .docx, .docm, .dotx and .dotm, the older .doc and .dot,
  from the first Word for Windows to Word 2003, rich text (.rtf) and Word XML documents (.xml). A web
  page or rich text under a Word file's name opens too, with the page size, headers, footers, lists
  and page numbers Word saved in it. Dropping a file on the window, the command line and the MCP
  server work the same way. TagCraft reads the Word file itself; no other program is needed, and
  the Word file is not changed.
- The Word file opens as a tagged PDF, set page by page with the fonts, line breaks and page
  breaks of the document: headings (H1 to H6, never skipping a level), paragraphs, bulleted and
  numbered lists with their sublists, tables with the header rows Word marks, the table of
  contents with its links, footnotes and endnotes with their numbers, links, text boxes, and
  pictures with the alternative text given in Word, SVG ones too. Headers, footers and page numbers are
  artifacts.
- The document's title and language come from the Word file, and so does the language of each
  paragraph or part of one that is in another language.
- The PDF is made in the background: a long Word file shows a progress window with Cancel, and the
  window stays alive.
- Files set in Calibri or Cambria keep their lines and pages on a computer without those fonts: TagCraft
  brings Carlito and Caladea, which have the same widths.
- Fonts of the Word file that are not on the computer, in its text, charts, pictures and equations,
  are named with the font drawn instead: in
  the status bar when the stand-in has the same widths, and in a message when lines and pages can
  break in other places than they do in Word. Text set in Times, Helvetica or Courier is drawn in
  Times New Roman, Arial or Courier New where the computer has those.
- A Word form's fields become PDF form fields that can be filled in: text fields, check boxes, option
  buttons and drop-down lists, from Word's older form fields, its content controls and the Control
  Toolbox, each named from its help text, its title or the words beside it, in a Form tag
  where it stands in its paragraph.
- The parts of a master document that are files of their own are put in their places.
- Equations, Word's ready-made shapes, WordArt and drawings are drawn as they are in Word, and
  equations are tagged as formulas. Page counts and other fields show what Word printed, and a field
  for today's date shows today's.
- Charts are drawn as charts, with their axes, legends, labels and titles: columns, bars, lines, pies,
  areas, points, bubbles, radars, surfaces and share prices, flat and in 3-D, and Word 2016's kinds. A
  map chart is drawn from the outlines saved in the file, or from TagCraft's own of countries, states,
  provinces, regions and the counties of the United States.
- Text deleted with tracked changes is left out, with the rows, columns and list numbers that went
  with it; inserted text is in.
- Borders of pages, paragraphs, tables and pictures are drawn with their double, thick and thin
  and shaded lines or their little pictures (apples, stars), tables have their styles, and pictures
  are cut to the shapes Word cuts them to. Shadows, glows, soft edges, reflections, bevels and 3-D
  turns of pictures and shapes are drawn, and are decoration to a screen reader.
- SmartArt is drawn as shapes, and its words are tagged as text, with its bullets and numbers as lists.
  Where the file has no drawing of it, TagCraft lays it out by the rules the file has for it.
- Page colours, fades, patterns and background pictures are drawn when the Word file shows them. They
  are decoration, so screen readers skip them.
- Where the Word file asks for automatic hyphenation, long words are broken at the ends of lines by
  the rules of their language: most languages of Europe, Turkish, Turkmen, Kazakh, Mongolian, Georgian,
  Armenian, Afrikaans, Indonesian, Malay and the languages of India. A screen reader gets each word
  whole. Words in other languages are not broken.
- A file set up as a booklet, or with two pages on a sheet, gets a PDF page for each of its pages,
  in reading order.
- A Word file protected with a password asks for it; the PDF has none.
- The PDF is new and not saved: Save offers the Word file's name and folder.
- `tagcraft --word in.docx [out.pdf]` makes the PDF without opening a window, and
  `tagcraft --check in.docx` checks it.

## Files and pages

- TagCraft opens and saves PDF files, writing tags, properties, the role map, metadata,
  bookmarks, annotations, form fields and fonts into them.
- Pages are drawn with TagCraft's own PDF renderer, so fonts on the page can look slightly
  different from other viewers. After a tool changes page content, the page updates straight
  away.
- TagCraft is open source under the Apache License 2.0 (see [LICENSE](../LICENSE)); it needs no
  licence key or sign-in.
