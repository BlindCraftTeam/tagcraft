# Using TagCraft from an AI assistant (MCP)

TagCraft can work as an **MCP server**. MCP (Model Context Protocol) is the standard way AI
assistants such as Claude Code and Claude Desktop use outside tools. Connect TagCraft once, and
you can ask the assistant things like:

- "Open ~/Documents/report.pdf in TagCraft and tell me what stops it from being accessible."
- "Give every figure in it a sensible alternative text, set the language to en-GB, and save
  it as report-accessible.pdf."
- "Link the table of contents to the headings and check it again."
- "This PDF has no tags. Tag it page by page: headings, paragraphs, lists, and the running
  header as an artifact. Show me each page's reading order when you're done."
- "Make the form in application.pdf accessible: name every field and read me the names to
  check."

The assistant uses the same checker and repair tools as the TagCraft window. TagCraft itself
runs on your computer; it reads and writes only the files the assistant names.

## Connect it

TagCraft must be installed first. The server is started with `tagcraft --mcp`; where the
program is depends on how TagCraft was installed:

| Installed with | The program |
|---|---|
| The Debian, RPM or Arch package | `/usr/bin/tagcraft` |
| The source code (`sh packaging/install.sh`) | `~/.local/bin/tagcraft` |
| The Flatpak, Windows or macOS | see below |

The examples below use `~/.local/bin/tagcraft`; put your own path in its place.

**Claude Code** – in a terminal:

    claude mcp add tagcraft -- ~/.local/bin/tagcraft --mcp

**Claude Desktop** – add this to its `claude_desktop_config.json` (Settings → Developer → Edit
Config), with your own home folder in the path, then restart Claude Desktop:

```json
{
  "mcpServers": {
    "tagcraft": {
      "command": "/home/YOUR-NAME/.local/bin/tagcraft",
      "args": ["--mcp"]
    }
  }
}
```

**Other MCP clients** – a local (stdio) server with the command `~/.local/bin/tagcraft` and the
argument `--mcp`.

**TagCraft as a Flatpak** – the command is `flatpak` with the arguments
`run io.github.BlindCraftTeam.TagCraft --mcp`, for example:

    claude mcp add tagcraft -- flatpak run io.github.BlindCraftTeam.TagCraft --mcp

The Flatpak can reach PDFs in your home folder.

**Windows** – the command is the installed `TagCraft.exe` with the argument `--mcp`, for example
`C:\Users\YOUR-NAME\AppData\Local\Programs\TagCraft\TagCraft.exe` (or wherever you unzipped the
portable version):

    claude mcp add tagcraft -- "%LOCALAPPDATA%\Programs\TagCraft\TagCraft.exe" --mcp

In `claude_desktop_config.json`, write the path with double backslashes
(`"C:\\Users\\YOUR-NAME\\AppData\\Local\\Programs\\TagCraft\\TagCraft.exe"`).

**macOS** – the command is the program inside the app, with the argument `--mcp`:

    claude mcp add tagcraft -- /Applications/TagCraft.app/Contents/MacOS/tagcraft --mcp

## What the assistant can do

| Tool | What it does |
|---|---|
| `open_pdf` | Open a PDF (one at a time), or a Word file (.docx, .doc, .rtf and Word's other kinds), which opens as the tagged PDF made from it; `password` opens a Word file protected with one. The answer names the fonts of the Word file that are not on the computer, with the font drawn instead. |
| `document_info` | Pages, title, language, PDF/UA identifier, tagged flag, number of tags, unsaved changes, the pages that look scanned, and the form: how many fields, how many have no name or no tag, and whether it has an XFA part. |
| `list_content` | The page content as the Content list in the window shows it: each line of text, picture, drawing (a chart or diagram, with the words in it), form field and blank to fill in, with an id like `3:12`, its tag or "untagged", how it looks and where it is, and what untagged content looks like it should be ("looks like heading 1 (larger text)"). It can show one page, only untagged content, artifacts or form fields, and read two-column pages column by column. |
| `tag_content` | Tag content from `list_content` as one new tag (P, H1, Figure…), a list, or an artifact, placed in reading order. It can take the suggestion, give a Figure its alternative text, tag lines as a table (rows and cells, the first row column headers), and mark a running header or footer as an artifact on every page at once. It answers with what is left untagged on the page and the next untagged entry. |
| `name_field`, `name_all_fields` | Give form fields the names screen readers read, from what the form offers or the text beside them, and put each in a Form tag after its label. Naming every field also puts fields that had a name and no Form tag in one, and lists the names given, to check. Fields of a page that share a name, also one the form came with, each get a name of their own (the words beside each, else the field before it, else its number among them), and those are listed in the answer too. |
| `make_fields` | Turn blanks that only look like a form (underscores, drawn lines, boxes) into real fields named from their labels, or tag them as fields of a printed form. |
| `check` | Run the PDF/UA, WCAG and Quality checks; every problem with the tag it points at. It starts by naming pages that look scanned, so the assistant knows to run `ocr`. |
| `list_tags`, `get_tag` | The tag tree in reading order; one tag with all its properties. |
| `reading_order` | The document the way a screen reader reads it. |
| `set_tag_property` | Alternative text, actual text, expansion, language, title or ID of a tag. |
| `set_tag_type`, `set_table_cell` | Change a tag's type; make table cells headers with a scope. |
| `set_document` | Document title, language, show-title-in-window-bar. |
| `run_tool` | Any repair tool without options: apply standard tags, fix placement, rebuild the parent tree, set tab order, link descriptions, note IDs, reset zooms of link destinations, tag untagged text automatically (headings, paragraphs, lists, tables, links), put links in Link tags, artifact untagged content, fix CID-to-GID mapping, remove font glyph lists (CIDSet, CharSet) that don't match their font, flatten form XObjects, add the PDF/UA identifier, keep only the regular form of a hybrid XFA form and more. Each call is one Undo step. |
| `delete_empty_tags`, `insert_spaces`, `link_table_of_contents`, `create_bookmarks` | The tools that have options in the window, with sensible defaults. |
| `ocr` | Reads the text in scanned pages and pictures of text with the built-in Tesseract engine: `scope` page / all / figures, `language` (Tesseract code, default from the document language), `mode` tags (invisible tagged text, the picture becomes an artifact) or alt (the Figure's alternative text), `read_again` to replace an untagged text layer a scanner left. English is built in; other languages have to be downloaded in the window first. |
| `list_fonts`, `set_unicode_mapping` | See and correct what a font's characters read as. |
| `find_fonts`, `embed_fonts` | The fonts used without being embedded, whether each is installed, and the installed fonts that could stand in for it, best fit first; then embed the font itself, or one the user chooses in its place. |
| `undo` | Undo the last change. |
| `save_pdf` | Save (to the same file, or to a new path). A PDF made from a Word file has no file yet and needs a path. |

Changes stay in memory until `save_pdf`. Ask the assistant to save under a new name the first
time, so your original stays untouched.

## Good to know

- The MCP server has no window; the TagCraft window and the server don't share an open document.
- A page looks scanned when it shows pictures and no text at all: it needs `ocr`. A page whose
  only text is hidden, untagged text over pictures usually carries a scanner's own OCR, which
  can have mistakes: `tag_text_automatically` tags it as it is, `ocr` with `read_again` reads
  the page again.
- A tag's id looks like `12 0`; the assistant gets them from `list_tags` and `check`.
- A piece of content's id looks like `3:12` (page 3, item 12); the assistant gets them from
  `list_content`. Tagging and naming keep them. Tools that change the page's content
  (`make_fields`, `ocr`, `insert_spaces`, `undo` and the repair tools) can renumber it, so after
  those TagCraft asks the assistant to list the content again before it uses an id.
- Tagging by hand this way places each new tag in reading order for you, as the Content list in
  the window does. The assistant can work a page at a time: `list_content` with the page and
  "untagged" shows what is left.
- Answers to the assistant contain your document's text. If your assistant runs online (as
  Claude does), that text is sent to it, like anything else you show it.
