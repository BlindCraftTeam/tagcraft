# Accessibility statement for TagCraft

The Blind Craft Team builds TagCraft so that blind and low-vision people can make PDF documents accessible themselves: check a PDF, fix its tags, and save it, with a screen reader and the keyboard. A tool for accessibility has to be accessible itself.

## Our commitment

TagCraft aims to meet the Web Content Accessibility Guidelines (WCAG) 2.2 at levels A and AA, as applied to desktop software (W3C's WCAG2ICT guidance), and the Revised Section 508 Standards for software (Chapter 5) and its documentation (Chapter 6), and to work with the screen reader each person already uses: Orca on Linux, NVDA and Narrator on Windows, and VoiceOver on macOS. Where it falls short is listed under [Known limitations](#known-limitations).

## How TagCraft is accessible

**Keyboard**
- Tab and Shift+Tab move between the controls in the order they are on the screen: the File menu, the ribbon tabs and their buttons, the tag tree, the tabs on the right edge and their panel, the page, the Preview and the status bar. The ribbon tabs, the tabs on the right edge, the tag tree, the checker's results, the Content list and each group of choices in a dialog are one Tab stop each; the arrow keys, Home and End move inside them.
- Buttons that can't be used yet (with no document open, or no tag selected) stay in the Tab order and are read as unavailable, so you can find out what they are.
- The dividers between the panels ("Tag tree width", "Panel width", "Preview height") are Tab stops; the arrow keys make the panel beside them larger or smaller, and a screen reader reads their size in percent and can set it.
- Shortcuts: Ctrl+O opens a PDF, Ctrl+S saves, Ctrl+Shift+S saves under a new name, Ctrl+Z undoes, F5 runs the checks again, and Page Up and Page Down change the page.
- In the tag tree, Up and Down move between tags, Right and Left open and close a tag, Home and End go to the first and last, and Enter or Space selects it, so Properties shows it. Ctrl+Space adds a tag to the selection or takes it out, for Enclose.
- Tags can be moved without dragging: the Up, Down, Indent and Outdent buttons above the tree move the selected tag.
- In the checker's results, Enter or Space opens or closes a group of problems, and Enter on a problem selects the tag it points at.
- The Content tab lists each page's content, tagged or not, so a PDF can be read and tagged without seeing it: Up and Down move between entries, Right and Left open and close a page or an entry's lines. Space, Ctrl+Space and Shift with Up or Down choose entries; 1 to 6, P, L, F and A tag them as a heading, paragraph, list, figure or artifact, S as the entry's suggestion ("Looks like heading 1"), and Enter opens Tag as… for any other tag. Shift+A marks a running header or footer as an artifact on every page, and O reads a picture of text, or text that can't be read, with OCR. New tags go where they belong in reading order, and the list moves on to the next untagged entry. Tagging a Figure asks for its alternative text. The list can follow the file's order or read the page top to bottom, column by column. The entry you are on is outlined on the page.
- A form's fields are in the Content list, each after the text that labels it, read with their kind, name, state and the text beside them. N names a field from what the form offers or that text and puts it in a Form tag; Enter types a name and marks it required; Name every field does every field at once. A radio group is named with its question. In the Checker, Enter on a form field problem goes to the field.
- A form made for printing has its blanks (underscores, lines to write on, boxes to tick) in the Content list; M makes one a fillable field named from its label, Enter chooses its name and kind or makes it a field of a printed form, and Make fields from every blank does them all.
- In a text field, Enter applies the value. Escape closes a menu or a dialog.
- A dialog takes focus when it opens, keeps it until it closes, and gives it back to the control that opened it. One that is taller than the window scrolls to the control that has focus.
- Ctrl and plus or minus make the whole window larger or smaller; Ctrl+0 goes back to the system's text size.

**Screen readers**
- TagCraft reports its window to the screen reader through the operating system's accessibility interface (AT-SPI on Linux, UI Automation on Windows, NSAccessibility on macOS).
- Every ribbon button and menu item is read by its name ("Rename Tags, button"); the picture on a button is not read.
- The ribbon tabs and the tabs on the right edge are real tabs that say which one is selected ("Checker, tab, selected").
- The tag tree is a tree: every tag is read with its type, its text, whether it is open, its level and its place among the tags beside it ("H1 tag: Spring at the Garden, collapsed, level 2, 1 of 9"). Each row sits inside its parent row, as in the system's own tree views, so NVDA and Orca both know its level; on macOS the tree is given as the system's outlines are, which is how VoiceOver moves through it.
- The checker's results are a tree in a table with the columns Issue and Count: each group is read with its number of errors or warnings, whether it is open and its level ("PDF/UA: 38 errors, expanded, level 1"), and each problem by its message.
- Rolemap, Destinations, the checker's results and the tables in dialogs are real tables with row and column headers, so a screen reader's table commands move through them by cell and say each column's header.
- The Content list is a tree too: each entry is read with its text, whether and how it is tagged, how it looks and where it is on the page ("Annual Report 2026. Untagged. Large, bold, top of page.").
- Every field and drop-down is named, and a drop-down says its choice ("Structure Type, combo box, Figure"). Its choices are read as a list, starting on the one that is chosen ("H4, 17 of 49, selected"). File and Help say they open a menu.
- Panel titles are headings (level 2) and the sections inside them level 3, so a screen reader's heading keys move between them.
- Dialogs are read as dialogs with their name ("Rename Tags dialog").
- The result of every action ("Saved report.pdf", "12 tags enclosed", "P tag added to the selection: 2 tags selected") is announced, with the checks' verdict, and "(again)" when the same message comes twice.
- While a screen reader is running, every piece of text in the window is a Tab stop, since a desktop program has no browse mode: "Role: Figure", "PDF/UA: identifier missing", warnings and the explanations in dialogs are all read with Tab.
- Preview (at the bottom) shows the document's text in the order a screen reader reads it, with the tag type of each piece ("H1: Spring at the Garden"), so you can hear the reading order without opening the PDF in another program.
- Problems with a tag are written in words in Properties ("This element needs alternative text"), never shown by color alone.

**Other ways to work, without the window**
- `tagcraft --check file.pdf` prints the checker's findings in a terminal, as plain text a screen reader reads line by line.
- `tagcraft --mcp` lets an AI assistant such as Claude Code or Claude Desktop open a PDF, check it, fix it with TagCraft's tools, tag its content and fix its forms the way the Content list does, and save it, from what you ask in your own words. See [docs/MCP.md](docs/MCP.md).
- Untagged text can be tagged in one step (Tag Text Automatically), and scanned pages read with OCR, so drawing boxes on the page with the mouse is not needed for those. Tag Text Automatically makes headings, paragraphs, lists, links, and tables with their header cells.

**Seeing the screen**
- TagCraft follows the system's settings, and a change to them shows within a few seconds:
  - **High contrast:** Windows' contrast themes, with their own colours; high contrast on GNOME and KDE. TagCraft says "High contrast is on."
  - **Dark mode** on Windows, GNOME and KDE.
  - **Text size:** Windows' "Make text bigger", GNOME's text scaling and KDE's font size.
  - **Font:** the system's interface font.
  - **Text cursor:** as thick as Windows sets it.
- TagCraft's text reads at 4.5:1 or more against its background (7:1 in high contrast; buttons that can't be used yet are paler), and icons, control edges and the focus ring at 3:1; TagCraft's tests check every colour.
- The page view zooms from 10 % to 500 %, with Fit Page and Page Width. The page is shown as it prints, or, with **Window Colours** on the Viewer tab, in the window's colours: its text in the text colour on the background colour, as high contrast or dark mode set them. The choice is kept for next time, and the PDF is not changed.
- The whole window, text and controls together, can be made larger with Ctrl and plus, on top of the system's text size; the size is kept for next time. At twice the size the side panels take a share of the window, so the page stays in view between them, and the panels' contents scroll. When the text is so large, or the window so small, that the window's parts no longer fit side by side (under 600 points of width, for example at 300 percent in a window 1360 pixels wide), they are stacked at the window's width: the ribbon with its groups under each other, the tag tree, the panel tabs in rows, the panel, the page and the Preview. The window then scrolls down only and follows the control that has focus, the status line stays in sight, and focus stays on its control when the parts are stacked or side by side again. Dialogs, menus, tips and the manual's window are no wider than the window, down to 320 points.
- On a small screen, or at a large scale, TagCraft starts filling the screen, so no part of it is past the edge.
- Everything that takes focus shows it with a ring, buttons that can't be used yet included.

**Nothing timed**
- Nothing you need to do has a time limit. OCR's progress is written as a number ("3 of 12 pictures done").

**The manual**
- The Getting Started manual opens from the ? menu in a window of its own, or as one HTML file in your web browser. Both have real headings, a linked table of contents, tables with headers, and a written description for every screenshot. In TagCraft's window the arrow keys, Page Up, Page Down, Home and End scroll it, Escape closes it, and focus goes back to the ? button. The web page fits a window 320 pixels wide without scrolling sideways. Chapter 13 covers using TagCraft with a screen reader and the keyboard.

## Known limitations

- **Tables and the page in a narrow window:** a table in a dialog (the cells of Table, the codes of Edit Unicode Mapping, the rows of Rename Tags, Fix Rolemapping and Add Links to Table of Content) and a page wider than the window scroll sideways inside their own area, so rows and columns keep their places.

## How we check it

- TagCraft's window and its dialogs are used with Orca on Linux, NVDA and Narrator on Windows, and VoiceOver on macOS, and what they say is checked against what each control should say, also with real key presses. Controls TagCraft draws itself (the ribbon buttons, menu items, tabs, the tag tree and the checker's results) are given their spoken name, role and state in the code.
- An audit against Section 508 and WCAG 2.2 AA, and what has been fixed since, is in [docs/accessibility-audit-2026-12-18.md](docs/accessibility-audit-2026-12-18.md).
- TagCraft's tests check the contrast of every colour in light, dark and high contrast.
- TagCraft's tests check the checker and the repair tools against small PDFs made for each rule, just below and just above each limit, so their findings can be trusted.
- Windows' contrast themes, "Make text bigger", sticky keys, filter keys and Magnifier are used with TagCraft in Windows, and 200 and 300 percent text on Linux and Windows. In windows 320, 330 and 590 points wide on Linux, the place of every control of every ribbon tab, panel, dialog and menu is compared with the window's width.
- The manual's automated tests check that every link in its table of contents leads to a heading and that every screenshot it names exists. Its web page is checked with axe, and for contrast, heading order and empty table cells.
- Every installer of TagCraft (Flatpak, `.deb`, `.rpm`, Arch package, Windows setup and zip, and macOS disk image) is installed, started and removed on GitHub's test machines, and each installed copy has to read a scanned page with OCR.

## Feedback

We want to hear from you about TagCraft's accessibility: anything that is hard to reach, not announced, not read by your screen reader, or hard to see.

Please open an issue at https://github.com/BlindCraftTeam/tagcraft/issues. If you use a screen reader, please tell us which one, its version, and your operating system.

This statement was written on December 18, 2026, and updated on December 28, 2026, for the version after 0.6.2.
