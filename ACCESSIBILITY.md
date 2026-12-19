# Accessibility statement for TagCraft

The Blind Craft Team builds TagCraft so that blind and low-vision people can make PDF documents accessible themselves: check a PDF, fix its tags, and save it, with a screen reader and the keyboard. A tool for accessibility has to be accessible itself.

## Our commitment

TagCraft aims to meet the Web Content Accessibility Guidelines (WCAG) 2.2 at levels A and AA, as applied to desktop software (W3C's WCAG2ICT guidance), and the Revised Section 508 Standards for software (Chapter 5) and its documentation (Chapter 6), and to work with the screen reader each person already uses: Orca on Linux, NVDA and Narrator on Windows, and VoiceOver on macOS. TagCraft doesn't meet all of this yet; what is still missing is listed under [Known limitations](#known-limitations).

## How TagCraft is accessible

**Keyboard**
- Tab and Shift+Tab move between the controls: the File menu, the ribbon tabs and their buttons, the tag tree, the tabs on the right edge and their fields, and the Preview.
- Shortcuts: Ctrl+O opens a PDF, Ctrl+S saves, Ctrl+Z undoes, F5 runs the checks again, and Page Up and Page Down change the page.
- In the tag tree, Up and Down move between tags, Right and Left open and close a tag, and Enter or Space selects it, so Properties shows it.
- Tags can be moved without dragging: the Up, Down, Indent and Outdent buttons above the tree move the selected tag.
- In the checker's results, Enter or Space opens or closes a group of problems, and Enter on a problem selects the tag it points at.
- In a text field, Enter applies the value. Escape closes a menu.
- Ctrl and plus or minus make the whole window larger or smaller; Ctrl+0 goes back to normal size.

**Screen readers**
- TagCraft reports its window to the screen reader through the operating system's accessibility interface (AT-SPI on Linux, UI Automation on Windows, NSAccessibility on macOS).
- Every ribbon button and menu item is read by its name ("Rename Tags, button"); the picture on a button is not read.
- The ribbon tabs and the tabs on the right edge are real tabs that say which one is selected ("Checker, tab, selected").
- Every tag in the tree is read with its type, level, whether it is open, and its text ("H1 tag, level 2, collapsed: Spring at the Garden").
- The checker's results are a tree too: each group is read with its number of errors or warnings and whether it is open, and each problem by its message.
- The page number field is named "Page number"; the Help button is named "Help".
- Preview (at the bottom) shows the document's text in the order a screen reader reads it, with the tag type of each piece, so you can hear the reading order without opening the PDF in another program.
- Problems with a tag are written in words in Properties ("This element needs alternative text"), never shown by color alone.

**Other ways to work, without the window**
- `tagcraft --check file.pdf` prints the checker's findings in a terminal, as plain text a screen reader reads line by line.
- `tagcraft --mcp` lets an AI assistant such as Claude Code or Claude Desktop open a PDF, check it, fix it with TagCraft's tools and save it, from what you ask in your own words. See [docs/MCP.md](docs/MCP.md).
- Untagged text can be tagged in one step (Tag Text Automatically), and scanned pages read with OCR, so drawing boxes on the page with the mouse is not needed for those.

**Seeing the screen**
- The page view zooms from 10 % to 500 %, with Fit Page and Page Width.
- The whole window, text and controls together, can be made larger with Ctrl and plus.
- The focused control is highlighted.

**Nothing timed**
- Nothing you need to do has a time limit. OCR's progress is written as a number ("3 of 12 pictures done").

**The manual**
- The Getting Started manual opens from the ? menu, as one HTML file in your web browser, with real headings, a linked table of contents, and a written description for every screenshot. Chapter 13 covers using TagCraft with Orca and the keyboard.

## Known limitations

- **Dialogs:** when a dialog opens (Insert new tag, Rename Tags, OCR Text in Images and the others), focus stays where it was; press Tab to reach the dialog. Escape doesn't close a dialog; use its Cancel or OK button.
- **Messages:** the result of an action ("Saved report.pdf", "12 tags enclosed") is written in the status bar at the bottom of the window, but it isn't announced; your screen reader has to read the status bar to hear it.
- **Colors and text size:** TagCraft has one light color scheme. It doesn't follow the system's dark mode, high contrast setting or text size.
- **Tag Selection** (drawing a box on the page to tag what it touches) needs a mouse. Tag Text Automatically, OCR and the MCP server are keyboard alternatives for most documents.
- **Selecting several tags** at once (for Enclose) needs Ctrl and a mouse click.
- **Screen readers tested:** TagCraft has been used with Orca on Linux. It hasn't yet been tested with NVDA, Narrator or VoiceOver.

## How we check it

- TagCraft's window is used with Orca on Linux. Controls TagCraft draws itself (the ribbon buttons, menu items, tabs, the tag tree and the checker's results) are given their spoken name, role and state in the code.
- TagCraft's checker gives the same results as the original program on all 65 test PDFs, and its repair tools give the same results on all 16 tool tests (see [MECHANICS.md](MECHANICS.md)), so its findings can be trusted.
- The manual's automated tests check that every link in its table of contents leads to a heading and that every screenshot it names exists.
- Every installer of TagCraft (Flatpak, `.deb`, `.rpm`, Arch package, Windows setup and zip, and macOS disk image) is installed, started and removed on GitHub's test machines, and each installed copy has to read a scanned page with OCR.

## Feedback

We want to hear from you about TagCraft's accessibility: anything that is hard to reach, not announced, not read by your screen reader, or hard to see.

Please open an issue at https://github.com/BlindCraftTeam/tagcraft/issues. If you use a screen reader, please tell us which one, its version, and your operating system.

This statement was written on December 18, 2026, for TagCraft version 0.1.0.
