TagCraft - PDF accessibility editor

Start TagCraft.exe. Open a PDF or a Word file with File > Open (Ctrl+O), or right-click it
in File Explorer and choose Open with > TagCraft.

The Getting Started manual is docs\MANUAL.html (in TagCraft: ? > User Manual).

Screen readers: TagCraft gives its interface to screen readers through Windows UI Automation.
It works with NVDA and Narrator. Chapter 13 of the manual covers screen readers and lists every key.
Keyboard: Tab moves between controls; in the tag tree Up/Down move, Right/Left open and close,
Enter or Space selects; Ctrl+O open, Ctrl+S save, Ctrl+Z undo, F5 re-check.

Command line (in a terminal, from this folder):
  TagCraft.exe --check file.pdf     prints the checker's findings
  TagCraft.exe --mcp                runs TagCraft as an MCP server for AI assistants
                                    (see docs\MCP.md)

Downloaded OCR languages are kept in %LOCALAPPDATA%\TagCraft\tessdata.

TagCraft is open-source software under the Apache License 2.0 (licenses\LICENSE.txt).
The licences of the parts built into it are in the licenses folder.
Source code: https://github.com/BlindCraftTeam/tagcraft
