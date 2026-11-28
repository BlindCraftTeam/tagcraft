# TagCraft and the original: feature by feature

This list goes through every command of the original's main window (its File menu, its
five ribbon tabs with their groups, the Help button and its panels) and says where each one
is in TagCraft. The tabs, groups, button names and their order are taken from the
original's own window layout, so the ribbon looks and is arranged the same way.

**Summary:** TagCraft has every command of the original except two: the **AI check** and
**axesFlip – Apply Template**. Both depend on outside products, see the end of this page.

✓ = in TagCraft, same place · ✗ = not in TagCraft

## File menu

| Original | TagCraft |
|---|---|
| Open, Close, Save, Save as..., Product Information, License Information, Quit | ✓ (Ctrl+O, Ctrl+S) |

## Logical Structure tab

| Group | Original | TagCraft |
|---|---|---|
| Tags & Roles | Rename Tags, Fix Roles, Apply Standard Tags, Delete Empty Tags | ✓ |
| Properties | Add Note IDs, Fix Placement | ✓ |
| Advanced | Remove broken MCRs, Repair Parent Keys, Remove Corrupt Elements, Rebuild Structural Parent Tree, Remove Logical Structure | ✓ |

## Content tab

| Group | Original | TagCraft |
|---|---|---|
| Content | Artifact non-tagged content, Remove Artifacts, Remove All Containers, Insert Spaces, Flatten FormXObjects | ✓ Insert Spaces has the original's four settings and its "Force use of built-in space font" option, with the same defaults and results |

## Font tab

| Group | Original | TagCraft |
|---|---|---|
| Font | Fix CID to GID Mapping, Edit Unicode Mapping | ✓ Edit Unicode Mapping lists each font's character codes with the text they read as, and lets you correct them |

## Extras tab

| Group | Original | TagCraft |
|---|---|---|
| Metadata | Add PDF/UA identifier, Remove Suspect Flag, Flag as tagged | ✓ |
| Annotations | Set Contents key of Link annotations, Delete Non-Referenced Link Annotations | ✓ |
| Navigation | Add Bookmarks, Set Tab Order, Create Destinations, Reset Zooms, Add Links to Table of Content | ✓ |
| Accessibility Support Properties | Remove Language Assignments, Remove Alternate Descriptions, Remove Replacement Text, Remove Expansion Text | ✓ |

## Viewer tab

| Group | Original | TagCraft |
|---|---|---|
| Navigation | Previous, page number, Next | ✓ (also Page Up / Page Down) |
| Zoom | Zoom Out, Zoom In, Zoom (10–500 %, Fit Page, Fit Page Width), Page Width | ✓ 100 % shows one screen pixel per point of the page, as the original does |
| Tools | Tag Selection, Table | ✓ Tag Selection takes everything the drawn box touches, as the original's does |

## Help (? button)

| Original | TagCraft |
|---|---|
| Help | ✓ the User Manual, Product Information and Open sample document |

## Panels

| Original | TagCraft |
|---|---|
| Logical Structure Tree: search, insert, delete, move, indent/outdent, enclose, drag and drop, right-click menu | ✓ laid out as the original's: framed icons, tag types, "Marked Content (…)" rows with the page objects inside (quoted text, Path, Image), annotation rows, Search Tag at the bottom; TagCraft adds a row of editing buttons |
| Right panel with tabs on its edge: Properties, Settings, Checker, Rolemap, Destinations | ✓ same tabs, same order |
| Properties: type, title, ID, language, alternative / actual / expansion text, placement, writing mode, bounding box, table attributes | ✓ |
| Checker: results tree PDF/UA, WCAG, Quality with counts; PDF/UA, Quality, WCAG, With/Without Contrast, AI boxes; Refresh | ✓ the same rules, messages and counts (see below); AI ✗ |
| Preview (reading order) at the bottom | ✓ |

## Same results as the original

The original was installed and run under Wine on this computer, and 62 test PDFs were
opened in both programs. For every file, the original's whole checker tree (every branch,
count and message) is the same as TagCraft's, and for the 16 files that test a tool, the
file the original saved after the tool is the same as TagCraft's. The details are in
`MECHANICS.md` and `mechanics-vs-original.json`.

## Not in TagCraft

- **AI check.** The original sends page images through a built-in image-recognition model to
  suggest tags. That model and the service around it aren't part of TagCraft, so the **AI**
  box under the checker is grey.
- **axesFlip – Apply Template.** This hands the document to axesFlip, a separate product. The
  original has a ribbon tab for it in its layout, but didn't show that tab when it ran here.
- Licence activation, trial watermark and sign-in: TagCraft needs none of them. TagCraft is
  open source under the Apache License 2.0 (see [LICENSE](../LICENSE)).

## Also in TagCraft

- **Undo** (File → Undo or Ctrl+Z), up to 30 steps, each tool one step.
- **Show tags on page** (Viewer tab), which draws a labelled box around every tagged item.
- **Tag Text Automatically** (Content tab, Recognition group): for PDFs with real text but no
  tags, tags every untagged text as paragraphs and headings (by text size), keeps form field
  lines apart and makes blank writing lines artifacts.
- **OCR Text in Images** (Content tab, Recognition group): reads scanned pages and pictures of
  text with the Tesseract OCR engine built into TagCraft (English included) and writes the text as invisible tagged text over the
  picture (one P tag per paragraph, the picture becomes an artifact), or as a Figure's
  alternative text. Other languages can be downloaded from the dialog.
- Works with the Orca screen reader and fully from the keyboard.
- `tagcraft --check file.pdf` prints the checker's results in a terminal, for many files at once.
- The User Manual inside the app.
- An MCP server (`tagcraft --mcp`), so AI assistants such as Claude can check and fix PDFs
  with TagCraft's tools: see [MCP.md](MCP.md).

## Files, look and feel

- **Files:** both open PDF files and save PDF files; TagCraft writes the same kinds of changes
  into the PDF (tags, properties, role map, metadata, bookmarks, annotations, fonts).
- **Layout:** the same as the original, seen running under Wine: the File menu and the five
  ribbon tabs with the same groups and buttons in the same order, each button a large
  picture above a one- or two-line name, the group's name under its buttons; the tag tree
  on the left, the page in the middle, the right panel with its tabs on the edge, and
  Preview at the bottom.
- **Pictures:** TagCraft's ribbon pictures are its own: a symbol for what a command works on
  (a tag, a link, a flag, a page…) with a small coloured mark for what it does (green plus
  to add, red cross to remove, wrench to fix, pencil to edit), drawn with the Phosphor icon
  set (MIT licence). The original's logo and artwork are not copied.
- **Not pixel-identical:** the original is a Windows program drawn with a commercial
  interface toolkit. TagCraft's colours, fonts and the shapes of controls are its own.
- **Page view:** TagCraft draws pages with its own PDF renderer, so fonts on the page can
  look slightly different from other viewers. After a tool changes page content (for
  example Insert Spaces or Flatten FormXObjects) the page picture updates straight away.
- **Dialogs:** the same options as the original's, laid out in TagCraft's own way.
