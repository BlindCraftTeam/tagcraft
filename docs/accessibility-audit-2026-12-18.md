# TagCraft accessibility audit, 2026-12-18

Audit of TagCraft 0.1.0 (main at `71c62be`) against the Revised Section 508 Standards and WCAG 2.2 Level A and AA, for keyboard-only, screen reader and low-vision users. It follows the method of the BlindCraft Launcher's audit (`blindcraft-launcher/docs/accessibility-audit-2026-12-15.md`); TagCraft uses the same egui 0.37, so most of the launcher's fixes apply here as they are.

TagCraft is a desktop program. Screen readers have no browse mode in it: Orca and NVDA read what has focus, and reach other text only by flat review or object navigation. So any text a person needs has to be reachable with Tab.

## How it was done

- **Linux, live tree:** TagCraft was run on KDE Wayland with the desktop accessibility switch on, and its tree was read through AT-SPI, which is what Orca gets. Read: the start screen; the sample document; a Figure and a Table tag selected (Properties); the Settings, Checker, Rolemap and Destinations tabs; the File menu; the Rename Tags and OCR Text in Images dialogs; the Preview; the Content ribbon. The switch was put back off afterwards; nothing was saved.
- **Windows, live tree:** the same build was run in the Windows 10 VM, in the signed-in session with NVDA running, and its UI Automation tree (what NVDA and Narrator get) was read at the same steps: start, sample document, Figure selected, Checker, Rename Tags dialog. The test files were removed afterwards.
- **Code:** `src/app.rs` and `src/icons.rs`, and egui's own keyboard code (`egui-0.37.0/src/memory/mod.rs`) where it decides behaviour.
- **Colors:** contrast computed from the constants in `src/app.rs` and `src/icons.rs`.

Each finding says how it is known: **[Linux]** or **[Windows]** seen in that live tree, **[Code]** read in the code.

### Not covered in the audit itself

All of these have been checked since: see [Fixed since the audit](#fixed-since-the-audit-2026-12-19) and [Second round](#second-round-2026-12-25-and-26).

- Speech: what Orca and NVDA actually say. The trees show what they are given, not how they read it.
- Real key presses. Tab order was taken from the order controls are created, which is the order egui's Tab follows.
- The Font, Extras and Viewer ribbons, and the dialogs other than Rename Tags and OCR (Insert, Enclose, Change type, Delete Empty Tags, Fix Rolemapping, Bookmarks, Destinations, Insert Spaces, Table, Link Table of Contents, Edit Unicode Mapping, the save question, messages).
- Text at 200% and 300%.
- macOS and VoiceOver.

---

## Fixed since the audit (2026-12-19)

Fixed in the order of section 4 and checked with Orca 51.2 (its speech, in a closed-off session) and NVDA in the Windows VM (its speech log). Focus and presses were given through the accessibility interfaces; the zoom keys were also pressed as real keys on Windows.

- **Keyboard (Cause 1):** the tag tree, the checker and both tab lists are one Tab stop each, with the arrows, Home and End inside; egui's arrow-key focus moves are off elsewhere; Escape keeps focus; disabled ribbon buttons stay in the Tab order, read as unavailable; Ctrl+Space adds a tag to the selection.
- **Focus and dialogs (Cause 5):** dialogs are modal, have the dialog role and their name, take focus, close with Escape and give focus back to the control that opened them. Heard: "Rename Tags dialog", then back on "Rename Tags button".
- **Announcements (Cause 6):** the status line is a polite live region, with "(again)" for a repeat; results add the checks' verdict. OCR's progress is a dialog with Cancel focused.
- **Names, roles and states (Causes 3, 4):** every drop-down and the Rename Tags, Rolemap and Table fields are named; drop-downs on Linux carry their choice as the description, since AccessKit doesn't pass it to Orca; ribbon buttons are buttons; tabs are selected; the tag tree and checker are trees with levels and expanded states; panel titles are level 2 headings and sections level 3; File and Help say they open a menu; each object has one name; the window is named on Linux. Heading and tree levels come out right on both systems (AccessKit counts them from 0; TagCraft's patched AccessKit adds 1 on Linux, see `vendor/README.md`).
- **Text reachable with Tab (Cause 2):** while a screen reader is listening, every piece of text is a Tab stop. "Role: Figure", "PDF/UA: identifier missing" and Preview's pieces ("H1: Spring at the Garden") are read as one.
- **System settings and contrast (Causes 7, 8):** see `src/look.rs`. TagCraft follows high contrast (Windows' contrast themes with their own colours; the desktop portal or GNOME on Linux), dark mode, the system's text size and interface font, and Windows' text cursor width, and follows a change within a few seconds, saying "High contrast is on." or the new text size. Every colour is in one palette in light, dark and high contrast; tests check text at 4.5:1 (7:1 in high contrast) and icons, edges and the focus ring at 3:1. Ctrl and plus, minus or 0 work on top of the system's text size and say the new size. The status line wraps instead of being cut. Hover texts reach NVDA as descriptions. The focus ring on a selected tree row was covered by the row's colour and is now drawn on top.

Seen: light, dark, High Contrast Black and White and 150% text on Linux (KDE settings given by a stand-in portal and settings file, so the desktop wasn't changed); dark mode and Segoe UI on Windows.

### Found with real key presses (2026-12-19), and fixed

Checked afterwards with real key presses in a closed-off session (KWin's remote desktop input), with Orca listening:

- **The Tab order didn't follow the screen:** after the ribbon came the status bar at the bottom, then Preview, the tabs on the right edge, the tag tree, Properties and the page. Now: the ribbon, the tag tree (its toolbar, the tree, then Search Tag at the bottom), the tabs on the right edge and their panel, the page, Preview and the status bar.
- **Ctrl+Space didn't add a tag to the selection:** Space also counts as a click on the row, and a click with Ctrl held toggles too, so the tag went in and out again. Selecting a tag with Enter, or adding or taking one out with Ctrl+Space, is now announced ("P tag added to the selection: 2 tags selected.").
- **The tree's toolbar buttons left the Tab order** while they couldn't be used (before a tag is selected). They stay now, read as unavailable, as the ribbon's do.
- **Opening Preview with Enter lost focus;** it stays on the Preview button now.
- **The panel dividers** were all "Resize panel" and did nothing from the keyboard. They are "Tag tree width", "Panel width" and "Preview height", and the arrow keys move them.

### Second round (2026-12-25 and 26)

What was still open is fixed and heard with Orca, NVDA, Narrator and VoiceOver:

- **Tables (502.3.3):** Rolemap, Destinations, the checker's results and the tables in dialogs are tables with row and column headers. AccessKit's Linux, Windows and macOS parts were patched for it (`vendor/README.md`). Heard: "9 errors, column header Count, row 3 of 26, column 2 of 2" (Narrator, checker), "column 2 of 3" (Narrator, Rolemap), "Table. Row 1 of 26. Selected" (VoiceOver, checker).
- **Groups of choices** are one Tab stop, with the arrow keys inside.
- **The size** chosen with Ctrl and plus is kept, on all three systems.
- **Large text:** the tabs on the right edge all show or scroll into view, and when the window's parts no longer fit, the whole window scrolls and follows focus. Looked at in pictures at 200 and 300 percent on Linux, and used at 200, 225 and 315 percent on Windows.
- **Windows' settings:** contrast themes (High Contrast Black and White, switched on and off while TagCraft runs), "Make text bigger", sticky keys (a locked Ctrl too), filter keys, and Magnifier following focus.
- **macOS and VoiceOver:** the whole window and every dialog with real keys.
- **Focus rings** on the Help button, greyed-out toolbar buttons and the page.
- **Panel dividers** give their size in percent and can be set by a screen reader.
- **Small screens:** TagCraft starts filling the screen when its first size doesn't fit.
- **The manual (602.3):** the web page was checked with axe (no findings), and for contrast (6.16:1 or more), heading order, link texts, picture descriptions, empty table cells and a 320 pixel wide window. Fixed: short picture descriptions, empty group cells in two tables, a focus outline below 3:1, and sideways scrolling in a narrow window. The manual's window in TagCraft had headings that were plain text, links inside sentences that couldn't be used, no scrolling from the keyboard, and no focus when it opened; all fixed and heard with Orca, NVDA, Narrator and VoiceOver.
- **Drop-down lists:** their choices were toggle buttons; now they are options, focus starts on the chosen one, and each says whether it is chosen. Heard with Orca, NVDA, Narrator and VoiceOver. The Zoom menu's choices are radio items, heard with Orca and NVDA.
- **VoiceOver after a menu:** once an item of the File or Help menu had focus, VoiceOver read "divider, dimmed" instead of the button when focus came back to it. Fixed; opening a menu now also says how many items it has.

Left as they are, and listed in [ACCESSIBILITY.md](../ACCESSIBILITY.md#known-limitations): tables in dialogs and a page wider than the window scroll sideways inside their own area in a narrow window. (Sideways scrolling of the whole window at very large text was on that list; since 2026-12-28 the window's parts are stacked under 600 points of width and it scrolls down only, checked at 320, 330 and 590 points for every ribbon tab, panel, dialog and menu. The page view's own colours were on that list; since 2026-12-27 Window Colours on the Viewer tab shows the page in the window's colours, checked in a dark and a high contrast session. VoiceOver's box after a mouse click was on that list; heard again on 2026-12-27 on macOS 26, VoiceOver goes to what was clicked and reads it: a tab, a tree row, a text field, a check box, a drop-down list and the page.)

---

## 1. The causes behind most findings

### Cause 1. Keyboard model: arrows and Tab both move focus, and long lists are a Tab stop per item (keyboard, screen reader)

- **Arrows move focus everywhere.** egui moves focus with plain arrow keys to the nearest control on screen in that direction (`memory/mod.rs:590-596`). TagCraft doesn't turn this off, so outside the tag tree (which takes the arrows when a row has focus), an arrow key jumps to whatever is closest on screen, and the screen reader's own arrow keys are taken. [Code]
- **Escape drops focus.** Pressing Escape with no menu open clears keyboard focus (`memory/mod.rs:598-601`); the next Tab starts from the top of the window. [Code]
- **Every tag is a Tab stop.** Each row of the tag tree is focusable on its own, so Tab walks through every visible tag before reaching Properties. A real document has hundreds. The checker's results are the same. A tree should be one Tab stop with the arrows inside. [Linux] [Windows]
- **Tab lists are a Tab stop per tab:** the five ribbon tabs and the five tabs on the right edge are announced as tabs, which promises one Tab stop and arrows inside. [Linux]
- **The checker's results** take only Enter and Space; the arrows jump by screen position. **Home and End** do nothing in the tag tree or the checker. [Code]
- **Disabled buttons leave the Tab order.** With no document open, every ribbon tool button is disabled and Tab skips them, so a keyboard user can't find out what they are. [Linux]
- **Selecting several tags** (for Enclose) needs Ctrl and a mouse click. [Code]
- **Tag Selection** (drawing a box on the page) needs a mouse. Tag Text Automatically, OCR and the MCP server cover most documents. [Code]
- WCAG 2.1.1 Keyboard, 2.4.3 Focus Order, 4.1.2 Name, Role, Value.

### Cause 2. Text a screen reader can't get to (screen reader)

Only buttons, fields and the tree rows take focus, so this text is never read during normal Tab use [Linux] [Windows]:

- **Properties:** the tag's Role ("Role" then "Figure" as two loose labels), the warning "⚠ This element needs alternative text.", and the Content section (pages, number of child tags and content items, the tag's text).
- **Settings:** the PDF/UA state ("PDF/UA" then "identifier missing").
- **The verdict and results:** "This PDF contains errors: only partially accessible." and every status message ("Opened Sample document (2 pages, 24 tags).") are labels in the status bar.
- **Dialogs:** the OCR dialog's explanation, its note on where downloads come from, and "OCR makes mistakes: read the result in Preview"; the Rename Tags dialog's current tag names, which are labels beside the fields.
- **Tables made of loose labels:** Rolemap (Structure Type, Role) and Destinations (Name, Page, Type) are rows of separate labels with column titles that aren't headers. The checker's "Issue" and "Count" titles are the same.
- **Preview:** each piece of text is a Tab stop (good), but its tag type ("H1", "P", "Figure") is a separate label that isn't, so the reading order is heard without the structure.
- **The start screen's tip** ("Tip: drop a PDF file onto this window.").
- WCAG 1.3.1 Info and Relationships, 1.3.2 Meaningful Sequence, 2.1.1, 4.1.2.

### Cause 3. Controls with no name (screen reader)

- **Every drop-down outside the OCR dialog has no name** [Linux] [Windows]:
  - Properties: Structure Type, Placement, Writing Mode
  - Settings: Display in window title, Navigation Tab, Page Layout
  - Checker: With / Without Contrast
  - Rolemap: the Role of each row
  - The label is shown beside it but not attached, so the screen reader says only "combo box".
- **Rename Tags:** each "New Tag Name" field has no name. Orca gets an unnamed text field; NVDA gets "edit, Document" from its value. Nothing says which tag it renames. [Linux] [Windows]
- **Rolemap:** the Structure Type field has no name, and the delete button is named "✕". [Linux]
- **Names with symbols:** "+ Insert" and "+ Add" are read with "plus". [Linux]
- WCAG 4.1.2, 1.3.1, 2.4.6 Headings and Labels, 3.3.2 Labels or Instructions.

### Cause 4. Wrong or missing roles and states (screen reader)

- **Ribbon buttons are toggle buttons.** They are made with a "selected" state (`icons.rs:219`), so Orca gets "toggle button" and NVDA gets a Toggle pattern ("not pressed") for every command. They are plain buttons. [Linux] [Windows] [Code]
- **Tabs report "checked" (Linux) or a toggle state (Windows), not "selected".** Same cause as the launcher's. [Linux] [Windows]
- **The tag tree is not a tree.** The rows are tree items with no tree around them. Level and open/closed are only words in the name ("level 2, collapsed"); there is no level attribute and no expanded state. On Windows each row says it is a leaf (`ExpandCollapse: LeafNode`) and has a Toggle pattern, so NVDA can be told "not checked" and "no children" for a tag that has them. The checker's results are a flat list of tree items with the same problem. [Linux] [Windows]
- **No headings anywhere:** "Logical Structure Tree", "Properties", "Settings", "Checker", and the sections inside them (General, Layout, Content, Table, Metadata, User Interface, Window, Read, Language, Result) are plain labels. [Linux]
- **Label pairs aren't linked:** "Role: Figure", "PDF/UA: identifier missing" and the like are two unrelated labels. [Linux]
- **Radio groups have no group:** the OCR dialog's Read and Result choices are loose radio buttons; the "Read" and "Result" labels aren't attached. [Linux]
- **Menu buttons:** File and Help don't say they open a menu, or whether it is open. [Linux]
- **Dialogs aren't dialogs:** on Linux a dialog is a second frame inside the window; on Windows a separate top-level window. Neither has the dialog role or is modal. Each carries eight "Resize window … edge" objects. [Linux] [Windows]
- **Duplicates:** the status line, the ribbon tabs and every tree row carry the same text as both name and description, so they may be read twice. [Linux]
- **Window title:** on Linux the window reaches the screen reader with no name (Windows gets "Sample document – TagCraft"). [Linux] [Windows]
- **Two panel dividers** are both named "Resize panel" and are Tab stops, with nothing to tell them apart. [Linux]
- WCAG 4.1.2, 1.3.1, 2.4.6, 2.4.2 Page Titled.

### Cause 5. Focus is not moved, kept or given back (keyboard, screen reader)

- **Dialogs don't take focus.** Opening Rename Tags left focus on the ribbon button on Windows and on the window on Linux. A screen reader user hears nothing and has to find the dialog. [Linux] [Windows]
- **Dialogs aren't modal.** The whole window behind stays reachable with Tab and in the tree. [Linux] [Windows]
- **Escape doesn't close a dialog**, and closing one doesn't return focus to the control that opened it. [Code]
- WCAG 2.4.3, 2.1.2 No Keyboard Trap (not a trap, but focus is lost), 3.2.2 On Input.

### Cause 6. Results are never announced (screen reader)

- Every result of an action is written only in the status bar: opened, saved, tags changed, OCR finished, checks finished, errors. The status line is a plain label with no live region (no `live` attribute in the tree) [Linux], so nothing is spoken.
- The checker's verdict ("This PDF contains errors…") is the same.
- OCR's progress ("3 of 12 pictures done") is shown but not announced.
- WCAG 4.1.3 Status Messages.

### Cause 7. Colors, contrast, text size and the system's settings (low vision)

- **The system's settings aren't followed (508 503.2).** TagCraft has one light color scheme (`app.rs:227`). It doesn't follow high contrast, dark mode, the system's text size or font, or the text cursor width. [Code]
- **Text contrast below 4.5:1** [Code]:

  | Text | Contrast |
  |---|---|
  | Warnings in the checker and "The document changed: press Refresh…" (`WARN` #d98a00 on white) | 2.77:1 |
  | "unused" in Rolemap and the start screen's tip (`Color32::GRAY` on white) | 2.61:1 |

- **Non-text contrast below 3:1:** the orange frame of content items in the tag tree (#e07b1f) is 2.99:1. [Code]
- **Text size:** Ctrl and plus or minus scale the whole window (egui's default), but it isn't kept for next time and has no setting. Not checked at 200%. [Code]
- WCAG 1.4.3 Contrast, 1.4.11 Non-text Contrast, 1.4.4 Resize Text; Section 508 503.2.

### Cause 8. Text cut off or only on hover (low vision, keyboard)

- **The status line is cut to one line** with the whole message only on mouse hover (`app.rs:1147`). [Code]
- **Tag text in the tree is cut** at about 140 characters, in the name too ("…volunteer day…"). [Linux]
- **Hover-only text:** 64 hover texts in `app.rs`. On Linux the ribbon's and the tree toolbar's reach the screen reader as descriptions ("Give tags new names", "Move into the previous tag"). On Windows none of them do: the only help text in the whole UI Automation tree is the search field's placeholder. [Linux] [Windows] [Code]
- WCAG 1.4.13 Content on Hover or Focus, 1.4.10 Reflow.

---

## 2. What is already right

- Every ribbon button and menu item has a name; the picture isn't read. On Linux, ribbon buttons also carry a description of what they do. [Linux] [Windows]
- Tag tree rows are read with type, role mapping, level, state and text ("Heading4 tag mapped to H4, level 2, collapsed: Volunteer days"); the checker's groups with their count and state. [Linux] [Windows]
- The tag tree has arrow keys, and Enter or Space to select. Ctrl+O, Ctrl+S, Ctrl+Z, F5, Page Up and Page Down work from anywhere. [Code]
- Properties' text fields and the bounding box fields are named; the search field has a placeholder. [Linux] [Windows]
- The OCR dialog is well labelled: its drop-downs are named, its choices are radio buttons, and its check box has a description. [Linux]
- The page view is an image named with the page and the selected tag ("Page 2 of 2. Selected tag: Table."). [Linux] [Windows]
- Preview's text is focusable, so the reading order can be read with Tab. [Linux]
- Text colors other than the two above pass 4.5:1; the accent blue is 6.44:1. [Code]
- The window title names the document on Windows. [Windows]
- Everything can also be done without the window: `--check` and the MCP server.

---

## 3. Section 508 (Revised Standards) checklist

As it is on 2026-12-26. Sections 1 and 2 describe what was found on 2026-12-18.

What applies to a desktop app (E205, E207): WCAG 2.0 A and AA (less 2.4.1, 2.4.5, 3.2.3 and 3.2.4 for non-web software), Chapter 5 (502 and 503; 504 applies too, because TagCraft is an authoring tool for PDF), Chapter 6, and Chapter 3 where those don't reach.

| Item | Status | Why |
|---|---|---|
| 502.2.1 User control of platform features | Not applicable | |
| 502.2.2 No disruption of platform features | Supports | TagCraft changes no system setting. Used with sticky keys, filter keys and Magnifier on Windows. |
| 502.3.1 Object information | Supports | Every control has its role, state and name. |
| 502.3.2 Modification of object information | Supports | Buttons, tabs, tree rows and dividers can be used through the accessibility interface. |
| 502.3.3 Row, column and headers | Supports | Rolemap, Destinations, the checker's results and the tables in dialogs are tables with headers. |
| 502.3.4 Values | Supports | Drop-downs, spin buttons, fields and dividers give values. |
| 502.3.5 Modification of values | Supports | Fields, spin buttons and dividers can be set. |
| 502.3.6 Label relationships | Supports | Every field and drop-down carries its label as its name; label pairs are read as one. |
| 502.3.7 Hierarchical relationships | Supports | The tag tree, the checker and the Content list are trees with levels; dialogs and groups of choices are grouped. |
| 502.3.8 Text | Partially supports | As for the launcher: text is given as names; attributes of plain labels are not exposed. |
| 502.3.9 Modification of text | Supports | Text fields take set value. |
| 502.3.10 List of actions | Supports | |
| 502.3.11 Actions on objects | Supports | |
| 502.3.12 Focus cursor | Supports | Focus is exposed, goes into dialogs and comes back from them. |
| 502.3.13 Modification of focus cursor | Supports | Focus, the text cursor and the selection were set through UI Automation. |
| 502.3.14 Event notification | Supports | Results, focus, selection, values and expanded states are announced. |
| 503.2 User preferences | Supports | Colours, contrast, font, text size and text cursor come from the system. |
| 503.3 Alternative user interfaces | Not applicable | |
| 503.4 Caption and audio description controls | Not applicable | No video. |
| 504.2 Content creation or editing | Supports | TagCraft's purpose: it checks and repairs PDF/UA and WCAG, and keeps accessibility information when it saves. |
| 504.2.1 Preservation of information provided for accessibility in format conversion | Supports | TagCraft edits PDF in place; it doesn't convert formats. |
| 504.2.2 PDF export | Supports | Saved PDFs keep their tags and can carry the PDF/UA identifier. |
| 504.3 Prompts | Supports | The checker and Properties prompt for alternative text, language, title and the rest. |
| 504.4 Templates | Not applicable | No templates. |
| 602.2 Accessibility and compatibility features | Supports | ACCESSIBILITY.md and the manual's chapter 13. |
| 602.3 Electronic support documentation | Supports | The manual was audited on 2026-12-26 (see "Second round"). |
| 603 Support services | Partially supports | Accessibility features are described in ACCESSIBILITY.md and the manual's chapter 13 (603.2). Help is in writing, through GitHub issues, which need a GitHub account (603.3). |
| WCAG 2.0 A and AA | Supports, with exceptions | The exceptions are the known limitations in ACCESSIBILITY.md. Of WCAG 2.2, 1.4.10 Reflow is met in part: at very large text the window scrolls both ways. |
| 302 Functional performance criteria | Supports | Without vision: Orca, NVDA, Narrator and VoiceOver; limited vision: high contrast, dark mode, text size, magnifier; without color: problems are in words; hearing and speech: not used; limited manipulation: everything from the keyboard, one key at a time with sticky keys. |

---

## 4. Order to fix in

The launcher has already fixed each of these in the same toolkit; the file to start from is named.

1. **Keyboard model (Cause 1).** One Tab stop each for the tag tree, the checker and the two tab lists, with the arrows, Home and End inside; egui's arrow-key focus moves turned off elsewhere; Escape no longer clears focus; disabled ribbon buttons stay reachable and say why; Ctrl+Space to add a tag to the selection. Start from the launcher's `crates/ui/src/keys.rs`.
2. **Focus and dialogs (Cause 5).** Dialogs become modal with the dialog role, take focus on their first control, close with Escape, and give focus back to the control that opened them.
3. **Announcements (Cause 6).** A polite live status line for every result, with repeats still announced; errors as alerts. Start from the launcher's `a11y.rs` status line.
4. **Names, roles and states (Causes 3, 4).** Name every drop-down and the Rename Tags fields; ribbon buttons as buttons; tabs as selected; the tag tree and checker as real trees with levels and expanded states; headings for the panels and sections; menu buttons that say they open a menu; one name per object (no repeated descriptions); the window's title on Linux. Vendor the launcher's patched `accesskit_atspi_common` (heading levels on Linux).
5. **Text reachable with Tab (Cause 2).** Properties' Role, warning and Content as focusable read-only text; the verdict and last message as a Tab stop; Preview's pieces named with their tag type ("H1: Spring at the Garden"); dialog explanations reachable; Rolemap and Destinations as real tables (the launcher's table properties and its patched `accesskit_windows` and `accesskit_unix`).
6. **System settings and contrast (Causes 7, 8).** Follow high contrast, dark mode, text size and font (the launcher's `crates/native/src/appearance.rs`); fix the two text colors and the orange frame; keep the text size; the whole status message without hover; the tree's full text in the name or description.
7. **Then check with Orca and NVDA:** Orca's speech in a closed-off session as for the launcher, and NVDA in the Windows VM.
