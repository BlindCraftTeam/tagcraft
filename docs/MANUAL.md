# TagCraft – Getting Started

TagCraft checks and repairs the accessibility of PDF files on Linux, Windows and macOS. It shows a PDF's
**tags** (the hidden structure that tells a screen reader "this is a heading, this is a
list, this picture means …"), lets you edit them, and tests the file against **PDF/UA**,
**WCAG** and a set of quality rules.

**Where to find this manual:** in TagCraft, click the **?** button at the top right of the
window and choose **User Manual**; it opens in its own window inside TagCraft, with all
screenshots. **Contents** jumps back to the
chapter list, the arrow keys, **Page Up**, **Page Down**, **Home** and **End** scroll, **Escape**
closes it, **Open as web page** hands it to your program for web pages, and **Copy file
location** copies where the file is. After installing, the same page is the file
`~/.local/share/doc/tagcraft/MANUAL.html`, and in the TagCraft folder it is
`docs/MANUAL.html`. That one file holds every picture, so you can open it in any program
or copy it anywhere. (`MANUAL.md` is the editable source; its pictures are separate files
in the `images` folder beside it.)

![The Help menu under the ? button: User Manual, Product Information, Open sample document](images/help.png)

All screenshots in this manual show the built-in sample document, a two-page garden
newsletter with typical mistakes left in on purpose. You can open it yourself from
**? → Open sample document** and follow along.

---

## Contents

1. [Install and start](#1-install-and-start)
2. [The window at a glance](#2-the-window-at-a-glance)
3. [Workflow A – Check a PDF](#3-workflow-a--check-a-pdf)
4. [Workflow B – Fix document settings (title, language, PDF/UA)](#4-workflow-b--fix-document-settings)
5. [Workflow C – Add alternative text to pictures](#5-workflow-c--add-alternative-text-to-pictures)
6. [Workflow D – Edit the tag tree](#6-workflow-d--edit-the-tag-tree)
7. [Workflow E – Tag content by drawing a box](#7-workflow-e--tag-content-by-drawing-a-box)
8. [Workflow F – Custom tags and the role map](#8-workflow-f--custom-tags-and-the-role-map)
9. [Workflow G – Clean-up and repair tools](#9-workflow-g--clean-up-and-repair-tools)
10. [Workflow H – Bookmarks, destinations and links](#10-workflow-h--bookmarks-destinations-and-links)
11. [Check the reading order with Preview](#11-check-the-reading-order-with-preview)
12. [Save your work](#12-save-your-work)
13. [Using TagCraft with a screen reader and the keyboard](#13-using-tagcraft-with-a-screen-reader-and-the-keyboard)
14. [A complete example, start to finish](#14-a-complete-example-start-to-finish)
15. [Command line and troubleshooting](#15-command-line-and-troubleshooting)
16. [Licence](#16-licence)

---

## 1. Install and start

The easiest way is the [BlindCraft Launcher](https://github.com/BlindCraftTeam/blindcraft-launcher):
it picks the right file for your computer, installs TagCraft and tells you when an update is
out. To install by hand, each release on <https://github.com/BlindCraftTeam/tagcraft/releases>
has a file for every system:

| System | File |
|---|---|
| Any Linux (Flatpak) | `tagcraft-<version>-linux-x86_64.flatpak` |
| Debian, Ubuntu, Linux Mint | `tagcraft_<version>_amd64.deb` |
| Fedora, Red Hat, Rocky, Alma, openSUSE | `tagcraft-<version>-1.x86_64.rpm` |
| Arch Linux, EndeavourOS, Manjaro | `tagcraft-<version>-1-x86_64.pkg.tar.zst` |
| Windows | `tagcraft-<version>-windows-x86_64-setup.exe`, or the `.zip` to use without installing |
| macOS 11 or newer (Apple silicon and Intel) | `tagcraft-<version>-macos-universal.dmg` |

`SHA256SUMS.txt` lists each file's SHA-256, to check a download is complete and unchanged.

### Linux: Flatpak

Download `tagcraft-<version>-linux-x86_64.flatpak` and run, in a terminal:

    flatpak install --user tagcraft-<version>-linux-x86_64.flatpak

This installs for your own user, with no administrator password. Flatpak downloads the
freedesktop runtime from Flathub the first time. TagCraft then appears in your application
menu and under **Open With** for PDF and Word files; in a terminal it starts with
`flatpak run io.github.BlindCraftTeam.TagCraft file.pdf`. The Flatpak can read and write PDFs in
your home folder and download OCR languages; it keeps its own files in
`~/.var/app/io.github.BlindCraftTeam.TagCraft/`. Remove it with
`flatpak uninstall --user io.github.BlindCraftTeam.TagCraft`.

### Linux: Debian, Ubuntu, Fedora, openSUSE and Arch packages

These install TagCraft for everyone on the computer, so they ask for the administrator
password. In a terminal, in the folder you downloaded the file to:

| System | Install | Remove |
|---|---|---|
| Debian, Ubuntu, Linux Mint | `sudo apt install ./tagcraft_<version>_amd64.deb` | `sudo apt remove tagcraft` |
| Fedora, Red Hat, Rocky, Alma | `sudo dnf install ./tagcraft-<version>-1.x86_64.rpm` | `sudo dnf remove tagcraft` |
| openSUSE | `sudo zypper install ./tagcraft-<version>-1.x86_64.rpm` | `sudo zypper remove tagcraft` |
| Arch Linux, EndeavourOS, Manjaro | `sudo pacman -U tagcraft-<version>-1-x86_64.pkg.tar.zst` | `sudo pacman -R tagcraft` |

The package manager also installs the libraries TagCraft needs. TagCraft then appears in your
application menu and under **Open With** for PDF and Word files, and starts in a terminal with
`tagcraft file.pdf`. The program is `/usr/bin/tagcraft`; this manual is in
`/usr/share/tagcraft/docs/`. Downloaded OCR languages are kept in
`~/.local/share/tagcraft/tessdata`.

### Windows

Download `tagcraft-<version>-windows-x86_64-setup.exe` and run it. It installs for your user only
(no administrator rights) into `%LOCALAPPDATA%\Programs\TagCraft`, adds TagCraft to the Start
menu and to **Open with** for PDF and Word files, and can be removed in **Settings › Apps**. Windows may
show "Windows protected your PC" because the installer isn't signed; choose **More info** and
then **Run anyway**.

Without installing: unzip `tagcraft-<version>-windows-x86_64.zip` anywhere and start
`TagCraft.exe`. Downloaded OCR languages are kept in `%LOCALAPPDATA%\TagCraft\tessdata`.

### macOS

Open `tagcraft-<version>-macos-universal.dmg` and drag **TagCraft** onto **Applications**. The
same app runs on Apple silicon and Intel Macs.

The app isn't signed, so the first time macOS says "TagCraft" Not Opened. Allow it once. **Don't
press Return in the two warnings:** it presses **Move to Trash**, which removes TagCraft.

1. In the warning, choose **Done**.
2. Open **System Settings › Privacy & Security** and scroll down to **Security**. Next to
   "TagCraft" was blocked to protect your Mac, choose **Open Anyway**.
3. macOS asks once more: choose **Open Anyway**.
4. Type an administrator's name and password for this Mac, and choose **OK**.

On macOS 14 and older you can instead Control-click TagCraft in Applications and choose **Open**.
After that it starts like any other app. To open a PDF or a Word file from the Finder, Control-click it and
choose **Open With › TagCraft**, or drop it on TagCraft in the Dock.

Open PDFs and Word files with **File › Open** or by dragging them onto the window. Downloaded OCR languages are
kept in `~/Library/Application Support/TagCraft/tessdata`. Remove TagCraft by moving it from
Applications to the Bin.

### Linux: from the source code

**Install** – open a terminal in the TagCraft folder and run:

    sh packaging/install.sh

This builds the program (the first time takes a few minutes), then installs:

| What | Where |
|---|---|
| The program | `~/.local/bin/tagcraft` |
| The application-menu entry | `~/.local/share/applications/io.github.BlindCraftTeam.TagCraft.desktop` |
| The icon (all sizes) | `~/.local/share/icons/hicolor/…/tagcraft-….png` and `.svg` |

**Start** – any of these:

- Open your application menu and choose **TagCraft** (under Office).
- In your file manager, right-click a PDF or a Word file → **Open With** → **TagCraft**.
- In a terminal: `tagcraft my-file.pdf` (or `~/.local/bin/tagcraft my-file.pdf`).
- Without installing: `./run.sh my-file.pdf` from the TagCraft folder.

**Remove** – `sh packaging/install.sh --uninstall` deletes exactly the files listed above.

When TagCraft starts without a file you see the start screen:

![Start screen with no document open](images/start.png)

Click **Open PDF or Word file…** (or press **Ctrl+O**), click **Open the sample document**, or
simply drag a PDF or Word file from your file manager onto the window. A Word file opens as the
tagged PDF TagCraft makes from it ([Start from a Word file](#start-from-a-word-file)).

---

## 2. The window at a glance

![Main window with the sample document](images/overview.png)

| Area | What it does |
|---|---|
| **Ribbon** (top) | **File** opens the file menu; the tabs **Logical Structure**, **Content**, **Font**, **Extras** and **Viewer** each show a row of buttons, sorted into named groups. Every button has a picture above its name. **?** at the far right opens the Help menu. If a tab has more buttons than fit, scroll it sideways. |
| **Logical Structure Tree** (left) | Every tag in the document, in reading order: each tag with a green-framed icon and its type (H1, P, Figure, Table…), and inside it its page content. Editing buttons at the top, **Search Tag** at the bottom. |
| **Page view** (middle) | The PDF page. Click something on the page to select its tag in the tree. |
| **Side panel** (right) | Six tabs on its right edge: **Properties** of the selected tag, the page **Content** as a list, document **Settings**, the **Checker** results, the **Rolemap**, and named **Destinations**. |
| **Preview** (bottom) | Click it to see how a screen reader will read the document. |
| **Status bar** (very bottom) | What the last action did (left) and the overall check result (right). |

The title bar shows the document's name. A dot after it (for example
*Sample document •*) means there are unsaved changes.

**In a narrow window, or with very large text** (under 600 points of width, for example
at 300 percent in a window 1360 pixels wide), the parts are stacked at the window's
width instead: the ribbon with its groups under each other, the tag tree, the panel's
tabs in rows, the panel, the page view and the Preview. The window then scrolls down
only and follows the control that has focus; dialogs, menus and this manual's window
are as narrow as the window. Tables in dialogs and a page wider than the window scroll
sideways inside their own area.

**File menu:** Open, Close, Save, Save as..., Undo, Product Information, License
Information, Quit. **License Information** shows TagCraft's licence (see
[16. Licence](#16-licence)) and the open-source parts it is built from.

![The File menu: Open, Close, Save, Save as, Undo, Product Information, License Information, Quit](images/filemenu.png)

**Viewer tab:** **Previous** / page number / **Next** (Navigation) · **Zoom Out**,
**Zoom In**, **Zoom** (a menu of 10 % to 500 %, Fit Page and Fit Page Width) and
**Page Width** (Zoom) · **Window Colours** (Colours), which shows the page in the window's
colours, as high contrast or dark mode set them: its text in the text colour on the
background colour, and pictures in shades between the two. The choice is kept for next
time; the PDF is not changed · **Tag Selection**, **Table** and **Show tags on page**, which draws
a labelled box around every tagged item (Tools). At 100 % a page is shown with one
screen pixel for each point of the page.

![The Viewer tab: page number, zoom, Window Colours, Tag Selection, Table and Show tags on page](images/viewer.png)

---

## 3. Workflow A – Check a PDF

The checker runs by itself every time you open a file. After you change something it says
*"The document changed: press Refresh to check it again."*

1. Open the PDF.
2. Click the **Checker** tab on the right edge of the window. The status bar at the very
   bottom gives the verdict, for example *"This PDF contains errors: only partially
   accessible."*
3. The results are a tree with three branches, **PDF/UA**, **WCAG** and **Quality**, each
   with the number of findings in the **Count** column: ✖ for errors, ⚠ for warnings, ✔ for
   checks that passed. Click the arrow in front of a line to open it.
4. Below the tree, tick or untick **PDF/UA**, **Quality** and **WCAG** to choose which sets
   run, and choose **With Contrast** or **Without Contrast** for the WCAG colour-contrast
   check. **AI** stays grey (see the feature list). Press **Refresh** or **F5** to run the
   checks again.

![The Checker tab with its results tree](images/checker.png)

5. The branches go from topic (for example *Logical Structure*) to check
   (*Alternative text for figures*) to each finding with its message.
6. **Click a finding** to jump to the tag that causes it: the tag is selected in the tree,
   shown on the page and opened in Properties.

The **WCAG** branch orders the findings by WCAG principle and success criterion
(1 Perceivable → 1.1 Text Alternatives → 1.1.1 Non-text Content, and so on):

![The WCAG branch opened down to the checks of 1.1.1 Non-text Content, each with its count](images/wcag.png)

The **Quality** branch lists things that are allowed but probably wrong, such as a
document whose first heading isn't H1, alternative text or a title that looks
machine-generated (for example a file name like `image001.png`), a Caption in the wrong
place, text tagged as an artifact in the middle of the page, or a tag's lines that end with no
space before the next line's first word (screen readers read the two words as one; **Insert
Spaces** fixes it):

![The Quality branch: a green check for each check that passed, a cross for missing bookmarks](images/quality.png)

**Tip:** work through PDF/UA first. Most WCAG findings disappear with it.

### Start from a Word file

TagCraft also opens Word files and makes a tagged PDF from each one itself. You need no other
program, and the Word file is not changed.

1. Choose **File → Open** (**Ctrl+O**) and pick the Word file: a `.docx`, `.docm`, `.dotx` or
   `.dotm` file, a `.doc` or `.dot` file from any Word for Windows up to Word 2003, a rich text file
   (`.rtf`) or a Word XML document (`.xml`). Dropping the file on TagCraft's window does the same.
   Some websites hand out web pages under a Word file's name (`.doc`); those open too.
2. If the file is protected with a password, TagCraft asks for it. It uses the password only to
   read the file; the PDF has none. After a password that does not open the file it asks again, in a
   window named **Wrong password**.
3. A long file takes a moment. While TagCraft works, a window named **Opening Word file**
   says so; its **Cancel** button stops it and opens nothing.
4. The status bar says *"Made a tagged PDF from … It is not saved yet"*. The PDF is in the
   window like any other, already tagged, and the checker has run.
5. Work through what the checker lists. These are things the Word file did not say: a picture
   with no alternative text, a document with no title, a table with no header row.
6. **File → Save** (**Ctrl+S**) offers the Word file's name and folder, ending in `.pdf`.

![A Word file opened in TagCraft: its page, the tag tree with a heading, a paragraph, a note reference, a part in French and a link, and the status bar saying a tagged PDF was made from garden-notes.docx](images/word.png)

What comes across from the Word file:

- **Headings** as H1 to H6. The levels are counted from the first one, so the PDF starts at H1
  and never skips a level, even where the Word file does.
- **Paragraphs, bulleted and numbered lists** with their sublists, and the **table of
  contents** with its links.
- **Tables**, with merged cells. A row is tagged as headers when Word has it marked *Repeat as
  header row at the top of each page*.
- **Footnotes and endnotes**, each with its number and the number that points to it in the text.
- **Links**, and **pictures** (SVG ones too) with the alternative text given in Word.
- **The title** (the Title in the file's properties, else the paragraph in the Title style, else
  the first heading) and **the language** of the document, and of each paragraph or part of one
  written in another language.
- **Form fields** (text fields, check boxes, option buttons and drop-down lists, from Word's older form
  fields, its content controls and its Control Toolbox) as PDF fields that can be filled in. Each is named from its
  help text or title in Word, else from the words beside it, and stands in a Form tag where it
  is in its paragraph.
- **Equations**, tagged as formulas, and **drawings**: Word's ready-made shapes, WordArt and text
  boxes, with the alternative text given in Word. Their shadows, glows, soft edges, bevels and 3-D
  turns are drawn, and screen readers leave those out.
- **SmartArt**, its words as text and its bullets and numbers as lists. Word 2007 saves no drawing of
  it: TagCraft then lays the boxes out by the rules the file has for them. In a diagram with many boxes
  moved by hand some may stand a little differently than in Word.
- **Charts**, drawn as charts and described with the alternative text given in Word. A map chart
  is drawn from the outlines Word saved in the file. Where the file has none, TagCraft uses its own, of
  the world's countries, their states, provinces and regions, and the counties of the United States; a
  line under the map names any place that has no outline. A map of towns or postal codes saved without
  outlines becomes a list of its places and their values.
- **Headers, footers and page numbers** as artifacts, which screen readers leave out.
- **Borders** of pages, paragraphs, tables and pictures, with their double and thick and thin
  lines. A page border made of Word's little pictures (apples, stars) gets TagCraft's own drawings of
  the same things.
- **Fields** as Word prints them: a field for today's date (`DATE`, `TIME`) shows today's, and one for the
  day the file was made or saved shows that day. A contents entry that points to a place no longer in
  the file says *"Error! Bookmark not defined."*, as in Word.
- **Master documents**: the parts that are files of their own are put in their places. Keep them where the
  Word file says they are, or in the same folder as it. TagCraft names those it could not open in a message,
  **Parts in other files**.
- **Tracked changes** as if you had accepted them all: deleted text is left out, inserted text is in.
- **Hyphenation**: where the Word file has *Automatic* hyphenation on, long words are broken at the
  ends of lines by the rules of their language: most languages of Europe, Turkish, Turkmen, Kazakh, Mongolian, Georgian,
  Armenian, Afrikaans, Indonesian, Malay and the languages of India. A screen reader gets each word
  whole. Words in other languages are not broken.
- **Booklets**: a file set up for *Book fold* or *2 pages per sheet* gets one PDF page for each
  of its pages, in reading order, not two side by side on a sheet.

The pages are set with the fonts the Word file names. Where one of them is not on your
computer, another font takes its place and TagCraft names both:

- A stand-in with the same widths keeps Word's line and page breaks. TagCraft brings two: Carlito for
  Calibri and Caladea for Cambria, the fonts Word long set new files in. The status bar names the fonts after *"Made a tagged PDF from …"*.
- With any other stand-in, lines and pages can break in other places than they do in Word. A
  message, **Fonts not on this computer**, lists each font and the font drawn instead, with
  the publisher's page for a font that is given away (**Copy** copies the message). To get
  Word's own lines, install the fonts and open the Word file again.
- Text set in the old font names Times, Helvetica and Courier is drawn in Times New Roman, Arial
  and Courier New where your computer has those, as Word on Windows draws it. They have the
  same widths, and TagCraft names no font as missing.
- A letter or sign that no font on your computer has is an empty box on the page, as in Word. The
  message names these characters by script, such as Thai or Hebrew. A screen reader still gets the
  character itself. To see it, install a font that has it and open the Word file again.
- Some computers have only the bold and italic faces of Cambria or Calibri. TagCraft then draws
  regular text in Caladea or Carlito, and names it as **Cambria Regular** or **Calibri Regular**.

---

## 4. Workflow B – Fix document settings

Three errors show up in almost every untreated PDF: no title, no document language, and
no PDF/UA identifier. All three are fixed in **Settings** on the right.

![The Settings tab: title, document language, PDF/UA identifier, user interface and window options](images/settings.png)

1. Click the **Settings** tab in the right panel.
2. **Title** – type the document's real title (not the file name) and press **Enter** or
   click elsewhere.
3. **Document language** – type a language tag such as `en-US`, `de-DE` or `fr-FR`, or
   click one of the **Common languages** buttons. TagCraft warns you if the tag doesn't
   look valid.
4. **PDF/UA** – if it says *identifier missing*, go to the **Extras** ribbon tab and
   click **Add PDF/UA identifier**.
5. Under **User Interface**, set **Display in window title** to **Document title**.
   PDF/UA requires this so that PDF readers show the title instead of the file name.
6. The other options (**Navigation Tab**, **Page Layout**, window options) only change how
   PDF readers open the file. They don't affect accessibility checks.

The checker updates straight away; the title, language and identifier errors disappear.

---

## 5. Workflow C – Add alternative text to pictures

Every picture that carries meaning needs a short description (alternative text). A
screen reader reads it instead of the picture.

1. Click the picture on the page, or click its **Figure** tag in the tree, or click the
   *"Alternative text missing for Figure"* line in the checker.
2. The right panel switches to **Properties**. A red line says
   *"This element needs alternative text."*
3. Type the description into **Alternative Text** and press **Enter** or click elsewhere.

![A Figure with alternative text filled in](images/alttext.png)

The tree now shows *"Alt: …"* next to the Figure, and *Alternative Descriptions* turns
green in the checker.

**Good alternative text** says what the picture means in this document, in one sentence,
without "image of". If a picture is pure decoration, don't describe it: make it an
artifact instead (see [Workflow E](#7-workflow-e--tag-content-by-drawing-a-box)).

### Other fields in Properties

![Properties of a selected header cell (TH): General, Layout and Table fields](images/properties.png)

| Field | Use it for |
|---|---|
| **Structure Type** | Change the tag type (for example P → H2). |
| **Role** | The standard type a custom tag stands for (read-only here; set in Rolemap). |
| **Title, ID** | Optional name and identifier for the tag. |
| **Language** | Only when this part is in another language than the document. |
| **Alternative Text** | Description for figures, formulas and links. |
| **Actual Text** | The exact text a screen reader should read instead of the content (for example for a word drawn as an image, or a ligature). |
| **Expansion Text** | The spoken form of an abbreviation, for example "Doctor" for "Dr.". |
| **Layout → Placement** | *Block* or *Inline*. Figures, formulas and forms directly inside sections or other grouping tags must be *Block*. |
| **Bounding Box** | Position of a figure on the page. **From content** fills it in automatically. |
| **Table** (for TH/TD) | Scope, headers, row/column span. |

---

## 6. Workflow D – Edit the tag tree

The tree is where you give the document its structure. Click the arrow to open a tag and see what it holds:

- **tags** have a green-framed icon and their type, for example *H1* or *P*; point at one to
  see its text (and its role, for a custom tag);
- **Marked Content (P)** rows (orange frame) are the pieces of the page a tag owns, named after
  the tag written in the page; open one to see the page objects in it: text in quotes
  ("Spring at the Garden"), *Path* for drawings, *Image* for pictures;
- **Link Annotation** (or another annotation type) is a link or note the tag owns.

![Opened tree: a table with rows, header cells and data cells](images/tree.png)

### Selecting

- **Click** a tag to select it. **Ctrl+click** adds or removes tags from the selection.
- **Search Tag** (below the tree) filters by tag type or text, for example `Figure` or
  `garden`.
- Clicking on the page selects the tag of what you clicked.

### Buttons above the tree

| Button | What it does |
|---|---|
| **+ Insert** | Adds a new tag after the selected one (see below). |
| **Delete** | Removes the selected tag; its content and children move up to its parent. |
| **Up / Down** | Moves the tag before or after its neighbour. |
| **Indent** | Makes the tag a child of the tag above it. |
| **Outdent** | Moves the tag one level up, after its parent. |
| **Enclose** | Wraps all selected tags in a new tag (for example several P tags in a Sect). |

![The Insert new tag dialog: a list of structure types and a box to type one](images/insert.png)

In the **Insert** dialog, choose the structure type from the list or type any name into
the box next to it, then click **OK**.

### Drag and drop

Drag a tag with the mouse and drop it on another one:

- dropped on the **upper edge** of a row → placed **before** it (a blue line shows),
- on the **lower edge** → placed **after** it,
- in the **middle** → placed **inside** it (the row gets a blue frame).

### Right-click menu

Right-click a tag for more options:

- **Insert new tag** → Before / After / Subordinated (inside).
- **Delete** → **Upmost tags** (remove only the tag, keep what's inside) or
  **Tags and content** (remove the tag and everything inside it from the structure –
  TagCraft asks for confirmation).
- **Enclose elements** → based on tag order, or on the order you selected them in.
- **Change type…**
- **Expand all below** / **Collapse**.

**Undo:** every change can be undone with **File → Undo** or **Ctrl+Z**, up to the last
30 changes. Each tool counts as one change, however much it changed.

---

## 7. Workflow E – Tag content by drawing a box

Use this for untagged PDFs, or for content that ended up in the wrong tag. With the
keyboard, use the **Content** tab instead: see
[The Content tab](#the-content-tab-every-pages-content-as-a-list) below.

1. Click **Tag Selection** on the **Viewer** tab (Tools group). The button stays
   highlighted while the tool is on.

   ![The Viewer tab with the Tag Selection button highlighted](images/tagtool.png)

2. On the page, **drag a box** over the content you want to tag. Everything the box **touches** counts, even if the box covers only part of it.
3. A dialog asks what to do with that content:

   ![The Tag Selection dialog: tag as a structure element or mark as an artifact, the structure type, and where the new tag goes](images/tagregion.png)

   - **Tag it as a structure element** – choose the type (P, H1, Figure…), then where
     the new tag goes: where it belongs in reading order, inside the selected tag, after
     the selected tag, or at the end of the document.
   - **Mark it as an artifact** – for decoration, page numbers, running headers and
     footers, background lines. Screen readers skip artifacts.

4. Click **OK**. Content that was already tagged elsewhere moves into the new tag.
5. Draw the next box, or click **Tag Selection** again to switch the tool off.

**Tip:** tag in reading order (top to bottom, left column before right) and use
"at the end of the document"; the tree then comes out in the right order.

### The Content tab: every page's content as a list

The **Content** tab on the right edge lists what is on each page, in the order the file
draws it, which is the reading order most programs write. It works with the keyboard and a
screen reader, and shows what is tagged and what isn't.

- Each page is a branch: *"Page 1 of 6: 63 items, 12 untagged"*. The first page is open.
- **Untagged text is listed a line at a time.** **Tagged text** is grouped by its tag, so a
  tagged paragraph is one entry. **Pictures** are entries of their own.
- Each entry says its text first, then its tag, then how it looks and where it is:
  *"Annual Report 2026. Untagged. Large, bold, top of page."* or *"The year began well.
  P tag. Middle of page."* Artifacts say *"Artifact"*.
- On screen, a tag type in its colour marks tagged entries, ○ marks untagged ones and ⊗
  artifacts.
- **Right** opens an entry into its lines, or a single line into its pieces, for when one
  word needs a different tag.
- The entry you are on is outlined on the page, and the page scrolls to it.
- **Enter** on a tagged entry selects its tag in the tag tree. Choosing a tag in the tag
  tree also takes the list to that tag's content.

**Tagging from the list.** This works for any PDF, without a mouse:

1. **Choose** what to tag. **Space** chooses the entry you are on, **Ctrl+Space** adds an
   entry or takes it out, and **Shift+Up / Down** chooses a run of entries. Chosen entries
   say *"selected"* and are shaded on the page. With nothing chosen, keys act on the entry
   you are on.
2. **Tag** it with one key:

   | Key | Tags it as |
   |---|---|
   | **1** to **6** | Heading 1 to 6 (H1 to H6) |
   | **P** | Paragraph (P) |
   | **L** | List: one list item for each line; a bullet or number becomes its label |
   | **F** | Figure |
   | **A** | Artifact (decoration, page numbers, running headers and footers) |
   | **S** | What the entry's suggestion says |
   | **Shift+A** | A running header or footer as an artifact on every page it repeats on |
   | **O** | Read it with OCR (a picture of text, or text that can't be read) |

   Or press **Enter** (or the **Tag as…** button under the list) to choose any tag type,
   or where the tag goes, in the Tag Selection dialog. It starts with the suggestion.
3. The new tag goes **where it belongs in reading order**: right after the tag that holds
   the content just before it. The tag tree stays in order without you having to place
   anything.
4. TagCraft says what it did and how much is left: *"Tagged as H1. 41 untagged entries
   left on this page."* The list moves on to the next untagged entry, so you can keep
   going. **Ctrl+Z** takes a tag back.

**Form fields.** A form's fields are in the list too, each right after the text that labels
it: *"Text field, no name. Next to: “First name”. Untagged. N names it: First name."* Its
kind (text field, check box, radio button, drop-down list, list box, button, signature
field), its name for screen readers, whether it is checked or what it holds, and whether it
is required are all read. **Show: Form fields** lists only the fields.

- **N** names the field with what the form itself offers (a hybrid form, like the IRS's, has
  a spoken name for each field), else the text beside it. It also puts the field in a
  **Form** tag after its label's tag (inside the list item, when its label is one) and sets
  the page's Tab order to follow the tags, then moves on to the next field without a name.
  Two fields after the same words stand in the order they are read. The text beside a field
  is the words on its left, else just above it; for a box to tick, the words on its right
  first. A paragraph of many lines on the left gives way to words just above the field, so do
  words on the left that stand higher or lower than the field when a caption sits right on it, and
  the "No" of a "Yes / No" far off to the left is not taken for the next line's label. A
  field nothing else names takes the paragraph it stands in (a box to tick at the end of
  its sentence), else the nearest words on the left of its line, however far. A box to tick
  that stands in its own words ("1 ☐ Rollover") takes those. Where fields side by side get
  one name, each takes the words that set it apart: those on the left of each box to tick
  ("Spouse: Yes"), else those over each one's column ("Dependent 2: Relationship"); so does a
  row of three or more fields to write in after one label. Names that more than one field
  of a page still has are told, so you can give each its own.
- **Enter** opens **Form Field**, to type the name (with any help it needs, such as *"Date
  of birth (month, day, year)"*) and mark the field **Required**.
- **Name every field** (under the list) names every field that has none and puts each in a
  Form tag. A field that has a name keeps it, and is put in a Form tag if it is in none. Fields
  of a page that share a name, also where the form came with it ("Last name" twice, "Check Yes"
  for every question), each get a name of their own: with the words beside each when those
  differ (*"b. Are you separated? Check Yes"*), else after the nearest field before it that has
  a name no other has (*"Last name, after Your first name and middle initial"*), else with its
  number among them (*"Phone (2 of 3)"*). Groups of radio buttons that share a name take the
  question each asks, and choices that say nothing the text beside them. The status line says
  how many got a name of their own. Then
  the list shows the form fields so you can check each name.
- A group of **radio buttons** is named with the question it asks. Buttons whose choices
  say nothing ("Choice1") get the text beside them as their choice, so a screen reader says
  "Yes" or "No".
- In the **Checker**, **Enter** on a form field problem goes to that field in the list.

**Forms that only look like forms.** A form made for printing has places to write and tick
but no fields. The list finds them, each after the text that labels it:
*"Blank to fill in (underscores), next to “Name”. Not a form field. M makes it a text
field."* It finds runs of underscores, drawn lines with a label just before them, box
characters (☐) and small drawn boxes. A box in a form laid out as a table is named by its row
and column: *"Owns a car: Yes"*.

- **M** makes the blank a fillable field: a text field or a check box, named from its label,
  in a Form tag after its label's. The underscores or line become an artifact.
- **Enter** opens **Make a Form Field**, to change the name, choose text field or check box,
  and choose a fillable field or a field of a printed form. A printed form's field is tagged
  so a screen reader can tell what it is ("First name, text field"), but isn't fillable.
- **Make fields from every blank** (under the list) does them all, fillable or printed.
- A form with an **XFA part** says so under the list. An XFA-only form can't meet PDF/UA, and
  TagCraft can't turn it into a regular form. A hybrid form (XFA and a regular form, as the
  IRS makes them) offers **Keep only the regular form**. The names of its fields come from the
  XFA part: a field that has no name yet takes its name from there before the part is removed,
  and the status line says how many did. The scripts that ask for a newer Adobe program when the
  XFA part can't be shown go with it; the form's other scripts stay.

Content that is already tagged moves into the new tag, and an artifact stops being one
(anything else in the same artifact stays an artifact). Entries chosen on two pages become
one tag: a paragraph that runs onto the next page is one paragraph. **T** tags the chosen
lines as a **table**: a row for each line, a cell for each column (the columns are found from
the gaps that run down through every row), the first row as column headers. The **Table**
dialog opens right away to check which cells are headers. Choosing **Table** in **Tag as…**,
or drawing a box around a table, does the same. Tagging a picture as a
**Figure** asks for its alternative text right away, and gives the Figure its place on the
page (its bounding box), as PDF/UA asks.
- **Show** chooses **All content**, **Untagged content** or **Artifacts**.
- **Order** chooses **As the file draws it** (the reading order most programs write) or
  **Top to bottom, column by column**, for files that draw their content in another order.
  A page drawn out of reading order says so: *"Page 3 of 8: 40 items, 40 untagged, drawn out
  of reading order"*.
- Drawn lines and shapes are summed up in one entry per page (*"14 lines and shapes"*).
  **List lines and shapes** shows them where they come.
- A chart or diagram is one entry, with the words in it, when the file keeps it as one
  drawing (a form object), or draws it on the page in colour with its labels around it: *"Drawing, 52 lines and shapes, with the words: training error (%), test
  error (%)"*. It looks like a figure: **F** tags all of it as one Figure, and **A** marks
  it as an artifact. Choosing only part of a drawing (by dragging over the page) moves that
  drawing into the page's own content first, so the part can be tagged.
- **Suggestions:** an untagged entry says what it looks like, as Tag Text Automatically
  sees it: *"Looks like heading 1 (larger text)"*, *"Looks like a list item (it starts with
  a bullet or number)"*, *"Looks like an artifact (a page number)"*. Text repeated at the top
  or bottom of many pages (a running header or footer) says *"it repeats on 12 pages"*.
- Text in a font with no character map reads *"Text that can't be read"*. **O** reads it
  with OCR, and so it does for a picture of text: the OCR dialog opens with the chosen
  entries as what to read.

---

## 8. Workflow F – Custom tags and the role map

Many programs write their own tag names (for example `Heading4` or `Body Text`). A screen
reader only understands the standard names, so every custom tag needs a **role**: the
standard tag it stands for. In the tree, custom tags show their role after an arrow,
for example *Volunteer days → H4*.

![The Rolemap tab: a table with the custom type Heading4, its role H4 and a Remove button](images/rolemap.png)

- **Rolemap** tab (right panel): every custom type with its role. Change a role with the
  drop-down, remove a mapping with ✖, add one with **+ Add**, then click **Apply**.
- **Fix Roles** (Logical Structure tab) lists every custom tag in the document with a
  suggested standard role, and removes mappings that wrongly remap standard tags:

  ![The Fix Rolemapping dialog: the custom tag Heading4 with a drop-down list for its role](images/fixroles.png)

- **Apply Standard Tags** (Logical Structure tab) goes further: it renames every custom
  tag to its role, so the role map is no longer needed.
- **Rename Tags** renames all tags of one type at once.

---

## 9. Workflow G – Clean-up and repair tools

Buttons that need more information first open a dialog.

### Logical Structure tab

![The Logical Structure tab with the groups Tags & Roles, Properties and Advanced](images/structure.png)

| Group | Button | What it does |
|---|---|---|
| Tags & Roles | **Rename Tags** | Renames every tag of one type. |
| Tags & Roles | **Fix Roles** | See [Workflow F](#8-workflow-f--custom-tags-and-the-role-map). |
| Tags & Roles | **Apply Standard Tags** | Renames custom tags to their standard role. |
| Tags & Roles | **Delete Empty Tags** | Removes tags that hold no content (see below). |
| Properties | **Add Note IDs** | Gives every Note tag the unique ID that PDF/UA requires. |
| Properties | **Fix Placement** | Sets *Placement: Block* on figures, formulas, forms and notes that sit directly in a grouping tag. |
| Advanced | **Remove broken MCRs**, **Repair Parent Keys**, **Remove Corrupt Elements** | Repair damaged structure trees. |
| Advanced | **Rebuild Structural Parent Tree** | Rebuilds the table that links page content back to its tags. Use it when the checker reports parent-tree errors. |
| Advanced | **Remove Logical Structure** | Deletes all tags (the page content stays). Asks first. |

**Delete Empty Tags** lets you choose which tag types to remove, and protects tags that
carry alternative or actual text:

![The Delete Empty Tags dialog: a check box for each tag type, and two to keep tags with alternative or actual text](images/deleteempty.png)

### Content tab

![The Content tab with the groups Content and Recognition](images/content.png)

| Button | What it does |
|---|---|
| **Artifact non-tagged content** | Marks every piece of page content that has no tag as an artifact. Do this **last**, after everything meaningful is tagged. |
| **Remove Artifacts** | Turns artifacts back into normal content so you can tag it. |
| **Remove All Containers** | Unwraps every marked-content container in the page content and keeps what was inside. This also cuts the link between content and its tags, so use it only when you are going to re-tag the document from scratch. |
| **Insert Spaces** | Adds real space characters between pieces of tagged text that are separated only by a gap or a line break, so screen readers and copy-and-paste don't run words together (see below). |
| **Flatten FormXObjects** | Moves drawings kept in separate "form" objects into the page itself, which makes them easier to tag. Forms that already hold tagged content are left alone. |
| **OCR Text in Images** | Reads the text in scanned pages and pictures of text and tags it (see below). A TagCraft addition. |
| **Tag Text Automatically** | Tags all the untagged text in one go (see below). A TagCraft addition. |

**Insert Spaces** has four settings, in percent:

![The Insert Spaces dialog with its four percentages and the space font check box](images/spaces.png)

| Setting | Default | Meaning |
|---|---|---|
| **Missing space width** (% of height) | 25 | How wide a space counts as, for fonts that have no space character. |
| **Acceptable base line displacement** (% of height) | 50 | Text that moves further up or down than this starts a new line: a space goes in. |
| **Max. truncation of space** (% of space width) | 70 | A gap narrower than a space still counts as one when it is at least this wide. |
| **Max. extent of space** (% of space width) | 500 | A gap wider than a space still counts as one up to a space plus this much; wider gaps are layout (columns, tables), not word breaks. |

**Force use of built-in space font** writes every space with TagCraft's own invisible
space font instead of the text's own font. Only tagged text is changed; untagged text and
artifacts are left as they are, and no space goes after a hyphen or a space that is already
there.

### OCR Text in Images (Content tab)

Scanned pages, and text that was turned into a picture, carry no real text: a screen reader
finds nothing to read. **OCR Text in Images** (Content tab, *Recognition* group) reads that
text with the free **Tesseract** OCR engine, which is built into TagCraft (nothing else to
install), and puts it into the document.

![The OCR Text in Images dialog: what to read, the language, and what to do with the text](images/ocr.png)

1. Choose what to read: **the selected tags** (for example a Figure tag over a scan),
   **the pictures on this page**, or **the pictures on all pages**. A page with no text at all
   is read as a whole even when TagCraft can't single out its picture (for example a scan
   painted through a pattern or kept in an annotation). Turned (landscape) pages are read
   upright.
   Many scanners add their own hidden text layer; pictures that have one are left out unless
   you tick **Read again**, which makes that old text an artifact and puts the new, tagged
   text in its place.
2. Choose the **language** of the text. The dialog starts with the document's language.
   **English is built into TagCraft.** For another language, pick it in the second list and
   click **Download**: TagCraft fetches Tesseract's official language file (1–15 MB) into
   `~/.local/share/tagcraft/tessdata`, with no administrator password, once. Language files
   installed with your system's package manager are listed too.
3. Choose the **result**:
   - **Tag the text** (usually right for scans): the words are written as invisible text
     exactly over the picture, the way scanners make "searchable" PDFs. Each paragraph
     becomes a **P** tag, placed where the picture's tag was, and the picture itself becomes
     an artifact, so a screen reader reads the text instead of the picture.
   - **Use the text as the alternative text** of the picture's Figure tag (for a picture
     that should stay a picture, such as a logo with words or a chart title).
4. Click **OK**. A window shows how many pictures have been read; **Cancel** stops without
   changing anything.

**Check the result:** OCR makes mistakes, especially with poor scans, small print, tables
and hand-writing. Read the new text in **Preview**, fix wrong words in the P tags'
**Actual Text** or re-tag, and use **Undo** (one step for the whole OCR run) if it went
wrong.


### Tag Text Automatically (Content tab)

Many PDFs made with a word processor's "Save as PDF" or "Print to PDF" have **real text but
no tags**. They can look like a picture, and a screen reader can't follow them, but the text
is there; OCR isn't needed (OCR says so and offers this instead). When you open such a file,
the empty Logical Structure Tree says so and has a **Tag the text automatically** button (for
a file with no text at all it offers **Read the text (OCR)** instead). **Tag Text
Automatically** (also on the Content tab) gives every untagged text a tag:

- lines are found from where the text sits, a column at a time on pages set in columns (as the
  Content list reads them; columns can also stand under a form), and neighbouring lines of the
  same size become one paragraph (**P**), until a line set in from the margin starts the
  next, or a bold start after the end of a sentence does ("Line 3. Enter your address"; a
  short line all in bold too), or a sentence starts under a short line that had room for its
  first word and ended no sentence (the last line of an address, then "Do not send the form
  to this address."). A figure's or table's caption stays one paragraph. A
  sentence that goes on at the top of the next column stays in its paragraph (the caption of
  a figure at the top of that column is read after it), and so does
  one that goes on at the top of the next page (also under a heading there that only says
  the section goes on, as "Instructions (continued)");
- text larger than the body text becomes a heading. A heading set on two or three lines is one
  heading; a whole sentence in larger letters stays a paragraph, and so does a form's name at the
  foot of a page. Where no text on the first page is larger, its first words are the title when
  they are bold. Larger signs and single letters (a formula on a line of its own) are no
  heading. Three or more larger lines that read on as one sentence (a notice set in
  large letters) are one paragraph. A bold line in the text's own size that names a numbered part and says what
  it is ("SECTION II: CLAIM INFORMATION", "Part 2. What you ask for") is a heading too, and so is a bold line that
  starts with a section's number of two parts or more ("3.1 Encoder and Decoder Stacks"; "3.2.1 ..." goes one level
  further down). Where such a part's bold name ends in a colon and plain words follow it on the same line
  ("Section 1. Employee Information: Employees must ..."), the name is the heading and the words after it a paragraph. Fonts named Medi, Demi or CMBX (TeX's bold) count as bold. Larger lines right under the title that stand over no text of their own (the
  names of those who wrote it, the office a form comes from) stay paragraphs. The first heading is **H1**,
  and a smaller heading goes one level below the larger one it comes after, so no level is skipped. Page
  numbers, running headers and footers, and text set sideways in the margin become artifacts. In a
  document of few pages, the words beside the page number at the top of a page are a header when
  they stand at the top or foot of another page too;
- each field line of a form (a label ending in a colon, or a line of underscores) becomes a
  paragraph of its own, the rows of a form with a line drawn between them are kept apart, and
  the blank writing lines become artifacts, and so do the dots that lead from a row's words to
  its number ("Wages . . . . . 1a" is read "Wages 1a"; three dots or more drawn by themselves);
- a **form drawn in boxes** is read a box at a time, and in a box each question, each numbered row
  and the words beside each box to tick become a paragraph of their own, as does each label that
  stands over its own field. Choices between two braces are read after the line they belong to,
  and the braces become artifacts, as do rows of dashes, the slashes printed in a box for a date and the dash between the boxes of a number.
  Lists set side by side in one frame are read one after another, each under its own heading: where a
  row of headings stands over columns divided by the same lines down, each heading is read with the column under it, and its first line, when bold, is tagged as a heading. In a
  form's head, the lines in the middle (its name) are read before the lines at the right (its
  number and date);
- words a program wrote in pieces are kept whole;
- a **list** becomes an L tag with its items (LI), each with its bullet or number (Lbl) and its
  text (LBody). Bullets, and numbers or letters that follow on from each other, start an item
  ("1.", "(a)", and a number or capital letter before a long dash: "2—", "B—");
  a list inside an item goes in that item, and so does a paragraph of the item that starts a new sentence after a gap (a P in the item's LBody). A list goes on over a page break, also when only its first
  item stands at the foot of the page, and an item's sentence that goes on at the top of the next page stays in the item;
- a note under a table or at a page's foot that starts with a small raised number or a star
  ("1 See ...", "* Note: ...") is a paragraph of its own;
- a **table** becomes a Table with its rows, its header cells (TH) and cells that span several
  rows or columns. TagCraft finds tables drawn with lines, and tables without lines whose cells
  line up in columns down three rows or more. A form's boxes aren't made into a table. In a
  table drawn with lines, under its column headers, the first cell of each row is a row header
  when every other cell of the rows holds a number (a table that is read both ways). Check
  each table's header cells in the Table dialog;
- the text of a **link** goes in a Link tag, with the link itself;
- a space is added where a line of a paragraph ends with no space before the next line's first
  word (as **Insert Spaces** does), so screen readers don't read the two words as one;
- a font that says a space is several blank characters (macOS writes it as tab, line break,
  space and no-break space) is corrected, so a space reads as one space.

Pictures and drawings (charts with their labels) are left for you to tag as figures, with
alternative text, and a table it isn't sure of is left as text (tag it with **T** in the Content
list). Read the result in **Preview**, change any
tag type in Properties (for example a line of choices that came out as a heading), and set
the document's title and language in **Settings**. **Undo** takes the whole run back.

### Font tab

![The Font tab: Embed Fonts, Fix CID to GID Mapping, Fix Font Glyph Lists and Edit Unicode Mapping](images/font.png)

| Button | What it does |
|---|---|
| **Embed Fonts** | Embeds the fonts the pages use without carrying them (the checker reports each as *Font not embedded*), so every reader sees the same letters. See below. |
| **Fix CID to GID Mapping** | Repairs a font setting PDF/UA requires for one kind of embedded font (the checker reports it as *Invalid "CIDToGIDMap" entry*). |
| **Fix Font Glyph Lists** | Removes a font's list of its glyphs (CIDSet or CharSet) when the list doesn't match the glyphs the embedded font has (the checker reports it as *The CIDSet … doesn't list exactly the glyphs*). Both lists are optional, so the font stays complete without them. |
| **Edit Unicode Mapping** | When a screen reader reads gibberish or nothing for some text, the font is missing its "this code means this letter" table. Pick the font (the list says how many codes have no mapping), tick **Show only codes without a Unicode mapping**, and type the right letter for each code; **Used in** shows where each code appears. **OK** writes the corrections into the font. |

![The Edit Unicode Mapping dialog: a table of codes, what each reads as now, a box for new text, and where it is used](images/unicode.png)

#### Embed Fonts

A PDF can name a font without carrying it. Then each reader's computer shows a font of its own
in its place, and PDF/UA doesn't allow that. **Embed Fonts** looks for each of these fonts on
your computer by the name the PDF gives it, and embeds it from there.

![The Embed Fonts dialog: a font, whether it is on this computer, and the font to embed it with](images/embedfonts.png)

- **Font** lists the fonts that aren't embedded, each with what will happen to it: found on
  this computer, embedded in its place, or not on this computer. A font for vertical writing
  says so (*vertical writing*). A font used only for invisible text (an OCR text layer) isn't
  listed: it isn't drawn, so PDF/UA doesn't need it embedded.
- Under it, TagCraft says how many characters the pages show in the font, and where the font
  is on your computer, or that it isn't installed. Install a missing font and open Embed Fonts
  again, or choose a font to use in its place.
- **Search the installed fonts** narrows the **Embed with** list to fonts whose name contains
  what you type.
- **Embed with** offers the font itself first when it's installed, then the installed fonts
  that fit best, each with how it fits: *widths match all 49 characters used* keeps the text
  exactly where it is; a font whose widths differ spaces the letters unevenly, and the checker
  reports it (*Glyph widths … differ*). **Don't embed it** leaves the font as it is.
- **OK** embeds the chosen fonts. Each is cut down to the letters the PDF can show; a font
  form fields type with is embedded whole, so new text typed into a field has its letters. A
  font whose licence doesn't allow embedding is never offered. **Undo** takes it all back.

**Chinese, Japanese and Korean fonts.** These fonts number their characters by Adobe's
character collections (Japan1, GB1, CNS1, Korea1), and the PDF reads its text through a
character map (*UniJIS-UCS2-H*, *90ms-RKSJ-H* and the like). TagCraft reads the map, finds the
text of each character, and embeds the glyph the installed font has for it, whether the
installed font has TrueType or PostScript outlines (Noto CJK, Source Han, Hiragino). For these
fonts, **Embed with** lists fonts with every glyph first, then fonts for the same region (a
Japanese document gets a Japanese face: other regions write some characters differently), then
fonts of the same style (Mincho or Gothic, serif or sans). A horizontal and a vertical font that
share one font are embedded together with one choice, and vertical writing gets the installed
font's vertical forms (corner brackets, the long vowel mark).

### Extras tab

![The Extras tab with the groups Metadata, Annotations, Navigation and Accessibility Support Properties](images/extras.png)

| Group | Button | What it does |
|---|---|---|
| Metadata | **Add PDF/UA identifier** | Writes the PDF/UA marker into the document's metadata. |
| Metadata | **Remove Suspect Flag** | Clears the "tags may be wrong" flag some converters set. |
| Metadata | **Flag as tagged** | Marks the file as a tagged PDF (needed for PDF/UA). |
| Annotations | **Tag Links** | Puts every link in a Link tag, inside the tag that holds its text and right after that text; a link without a description gets its text. Tag the text first. |
| Annotations | **Set Contents key of Link annotations** | Gives every link a description taken from its text. |
| Annotations | **Delete Non-Referenced Link Annotations** | Removes links that aren't connected to the tag tree. Asks first. |
| Navigation | **Add Bookmarks**, **Create Destinations**, **Add Links to Table of Content** | See [Workflow H](#10-workflow-h--bookmarks-destinations-and-links). |
| Navigation | **Set Tab Order** | Sets the tab order of every page to "follow the structure" (a PDF/UA rule). |
| Navigation | **Reset Zooms** | Makes every link keep the reader's zoom: links that jump to a fixed zoom level get "keep the current zoom" instead. |
| Accessibility Support Properties | **Remove Language Assignments / Alternate Descriptions / Replacement Text / Expansion Text** | Removes those properties everywhere, to start over. A dialog asks where (structure, tagged content, untagged content). |

![The Remove Language Assignments dialog: remove from the structure, tagged content or untagged content](images/removelang.png)

### Viewer tab: Tag Selection and Table

**Tag Selection** is [Workflow E](#7-workflow-e--tag-content-by-drawing-a-box).

**Table** works on the selected Table tag (or any tag inside a table). It shows the table
as a grid: tick **Header** for header cells (TH) and choose their **scope**: *Column* for
headers above their column, *Row* for headers at the start of their row. **First row is column
headers** and **First column is row headers** do a whole row or column at once.
Changes apply straight away; Undo works.

![The Table dialog: each cell with a Header check box, and a scope list for header cells](images/tableedit.png)

---

## 10. Workflow H – Bookmarks, destinations and links

Documents longer than a few pages should have bookmarks.

1. Make sure the headings are tagged as H1…H6.
2. **Extras → Add Bookmarks**
3. Choose which heading levels become bookmarks, and their style (bold, italic, colour,
   open or closed):

   ![The Create Bookmarks dialog: a row for each heading level H1 to H6 with bold, italic, color and open](images/bookmarks.png)

4. Click **OK**. Existing bookmarks are replaced.

**Destinations** (right panel) lists the named jump targets in the document.
**Create Destinations** (Extras tab) makes one for every heading, caption, link, list or
note (you choose which kinds), so other documents and links can point to them. In the
Destinations tab, click a name to go to its page, and ✖ in the Delete column to delete one you
don't need.

![The Destinations tab: a table with three destinations, their page and type, and a Delete button for each](images/dests.png)

**Links:** a link needs a Link tag, and the link itself needs a description. Once the text is
tagged, **Tag Links** (Extras tab) puts every link in a Link tag and gives it its text as the
description; **Set Contents key of Link annotations** sets descriptions alone. The checker
lists links that are missing either. **Reset Zooms** stops links from changing the reader's zoom.

**Table of contents:** for a table of contents tagged as TOC with one TOCI per entry,
**Add Links to Table of Content** gives each entry a working link to its heading. TagCraft
matches entries to headings by their text (leaders and page numbers are ignored); check
the matches, change any with the drop-down, untick entries to skip, then **OK**.

**Add Note IDs** (Logical Structure tab) gives every Note tag the unique ID that PDF/UA
requires.

---

## 11. Check the reading order with Preview

Click **Preview** at the bottom. It shows the document the way a screen reader reads it:
in tag order, with the tag type in front of each line. Figures show their alternative
text, or a red *[Figure without alternative text]*.

![The Preview, open at the bottom: the document in reading order, a tag type before each piece, and Figure without alternative text in red](images/preview.png)

Read it from top to bottom. If something comes in the wrong place, move its tag in the
tree ([Workflow D](#6-workflow-d--edit-the-tag-tree)).

---

## 12. Save your work

- **File → Save** (**Ctrl+S**) writes the changes into the file you opened.
- **File → Save as...** (**Ctrl+Shift+S**) writes a new file and leaves the original
  untouched. **Recommended for your first edits of a file.**
- Closing a document or quitting with unsaved changes asks whether to save first.
- A form from Adobe's tools can carry a *usage rights* signature, which signs the file exactly as
  it was. TagCraft takes it out of the saved copy, because Acrobat Reader lets nobody fill in a
  form whose signature no longer matches. If Reader says it can't save what you type into the
  form, keep only the regular form ([The Content tab](#the-content-tab-every-pages-content-as-a-list)).

---

## 13. Using TagCraft with a screen reader and the keyboard

TagCraft works with the **Orca** screen reader on Linux, **NVDA** and **Narrator** on
Windows, and **VoiceOver** on macOS. Buttons, check boxes, drop-downs, text fields, the
checker results, the page view and every tag in the tree have spoken names, for example
*"H1 tag: Spring at the Garden, collapsed, level 2"*.

| Keys | Action |
|---|---|
| **Tab / Shift+Tab** | Move between controls |
| **Ctrl+O** | Open a PDF or Word file |
| **Ctrl+S** | Save |
| **Ctrl+Shift+S** | Save as: asks for a name and place, and leaves the original as it was |
| **Ctrl+Z** | Undo |
| **F5** | Run the checks again |
| **Page Up / Page Down** | Previous / next page |
| In the File and Help menus: **Up / Down**, **Home / End** | Move between the items |
| On the ribbon tabs and the tabs on the right edge: **Left / Right** or **Up / Down** | Choose another tab |
| In the tag tree and the checker: **Up / Down** | Move to the previous / next row |
| In the tag tree and the checker: **Home / End** | Go to the first / last row |
| In the tag tree and the checker: **Right / Left** | Open / close a row |
| In the tag tree: **Enter** or **Space** | Select the tag (Properties then shows it) |
| In the tag tree: **Ctrl+Space** | Add the tag to the selection, or take it out (for Enclose) |
| In the checker: **Enter** on a problem | Select the tag it is about |
| In the Content list: **Up / Down**, **Home / End** | Move between entries |
| In the Content list: **Right / Left** | Open / close a page or an entry's lines |
| In the Content list: **Space**, **Ctrl+Space**, **Shift+Up / Down** | Choose an entry, add or take one out, choose a run |
| In the Content list: **1**–**6**, **P**, **L**, **F**, **A** | Tag the chosen entries as a heading, paragraph, list, figure or artifact |
| In the Content list: **T** | Tag the chosen lines as a table (the Table dialog opens to check its header cells) |
| In the Content list: **S**, **Shift+A**, **O** | Tag as suggested; a repeated header or footer as an artifact on every page; read with OCR |
| In the Content list, on a form field: **N**, **Enter** | Name it (and put it in a Form tag); type its name and mark it required |
| In the Content list, on a blank: **M**, **Enter** | Make it a fillable field; choose its name, kind, and fillable or printed |
| In the Content list: **Enter** | Tag as… (any tag type); on a tagged entry with nothing chosen, select its tag |
| **Enter** in a text field | Apply the value |
| **Escape** | Close a menu, a dialog or this manual |
| On a panel divider: **arrow keys** | Make the panel beside it larger / smaller (its size is read in percent of the window) |
| In this manual's window: **Up / Down**, **Page Up / Page Down**, **Home / End** | Scroll it |
| **Ctrl and plus / minus** | Make the whole window larger / smaller |
| **Ctrl+0** | Back to the system's text size |

On a Mac, press **Command** where this table says Ctrl, except for **Control+Space**. VoiceOver
reads the tag tree, the checker's results and the Content list as tables: the arrow keys and
VoiceOver's own keys (**Control+Option** with the arrows, and with **Space** to press) both move
through the rows.

Tab follows the window from top left to bottom right: the ribbon, the tag tree, the tabs on
the right edge and their panel, the page, the Preview and the status bar. The ribbon tabs,
the tabs on the right edge, the tag tree, the checker's results, the Content list and each group of
choices in a dialog are one Tab stop each:
Tab moves on to the next part of the window, and the arrow keys move inside. A mouse click moves
focus too, so the keys carry on from what you clicked.

While a screen reader is running, every piece of text in the window can be reached with
Tab, since a desktop program has no browse mode: for example *"Role: Figure"*, the warning
*"This element needs alternative text."* and the explanations in dialogs.

The result of every action (*"Saved report.pdf"*, *"12 tags enclosed"*) is announced, with
the checks' verdict. When a dialog opens, focus moves into it; when it closes, focus goes
back to the control that opened it.

The ribbon buttons, the File and Help menus and the tabs on the right edge are read by
their names (for example *"Rename Tags, button"*, *"Checker, tab, selected"*). Panel titles
are headings, so a screen reader's heading keys move between them.

The Rolemap, the Destinations, the checker's results and the tables in dialogs are tables with
column headers. Your screen reader's table commands move through them by row and column and say
each column's header: **Alt+Shift** with the arrows in Orca, **Ctrl+Alt** with the arrows in NVDA
and Narrator, and **Control+Option** with the arrows in VoiceOver. In the checker's results the arrow keys
read each row with its count (*"Basic requirements: 24 errors"*; Orca reads the count after the row's level).

TagCraft follows your system's high contrast, dark mode, text size and interface font, and
changes with them while it runs. The size you choose with Ctrl and plus is kept for next time. When
the text is so large that the window's parts no longer fit, the whole window scrolls, and it follows
the control that has focus; the status line stays in sight. On a small screen TagCraft starts filling
the screen.

If your screen reader says nothing in TagCraft, make sure it is running, then close and
start TagCraft again.

---

## 14. A complete example, start to finish

Making a typical exported PDF accessible usually follows this order (for a scanned PDF,
start with **Content → OCR Text in Images** on all pages, so there is text to tag):

1. **Open** the PDF and **Save as...** a copy right away.
2. Look at the **Checker** tab to see how much work there is. If the tree is empty, the PDF
   has no tags: use [Tag Text Automatically](#tag-text-automatically-content-tab), then tag the
   pictures and whatever it left in [the Content tab](#the-content-tab-every-pages-content-as-a-list)
   or by [drawing a box](#7-workflow-e--tag-content-by-drawing-a-box).
3. **Settings**: title, document language, *Display in window title → Document title*;
   **Extras → Add PDF/UA identifier**; **Extras → Flag as tagged**.
4. **Fix Roles** or **Apply Standard Tags** for custom tag names.
5. Go through the tree from top to bottom: right tag types (H1 before H2, lists as
   L/LI/Lbl/LBody, tables as Table/TR/TH/TD), **alternative text** for every figure.
6. **Delete Empty Tags**, **Fix Placement**, **Tag Links**, **Set Tab Order**,
   **Set Contents key of Link annotations**, **Add Note IDs** if there are notes.
7. **Add Bookmarks** for longer documents.
8. **Artifact non-tagged content** to mark everything left over as decoration.
9. **Preview**: read it through once.
10. **F5**: the verdict should now read that the PDF passes. Fix what's left by clicking
    each finding in the Checker tab.
11. **Save**.

---

## 15. Command line and troubleshooting

| Command | What it does |
|---|---|
| `tagcraft file.pdf` | Opens the file. A Word file opens as the tagged PDF made from it. |
| `tagcraft --check file.pdf` | Prints the checker's findings in the terminal and exits (no window). Handy for checking many files. A Word file is checked as the PDF made from it. |
| `tagcraft --word file.docx [out.pdf]` | Makes a tagged PDF from a Word file and exits (no window). Without a second name the PDF is written beside the Word file. It names the fonts of the Word file that are not on this computer, and the characters no font here has. For a file protected with a password, put the password in the `TAGCRAFT_WORD_PASSWORD` environment variable. |
| `tagcraft --screenshot out.png [file.pdf]` | Draws the window and saves a picture of it. |
| `tagcraft --mcp` | Runs TagCraft as an MCP server, so an AI assistant (Claude Code, Claude Desktop…) can check and fix PDFs with TagCraft's tools, tag content as the Content list does and fix forms. How to connect it: `docs/MCP.md` in the TagCraft folder, or `~/.local/share/doc/tagcraft/MCP.md` after installing. |
| `tagcraft --help` | Shows these options. |

**The menu entry doesn't appear after installing** – log out and back in once, or run
`update-desktop-database ~/.local/share/applications`.

**`tagcraft: command not found`** – `~/.local/bin` isn't on your PATH. Use the full
path `~/.local/bin/tagcraft`, or start it from the menu.

**A PDF won't open** – PDFs that need a password to open can't be loaded; remove the
protection in the program that made the file first. TagCraft shows the reason in a
message. (A Word file protected with a password does open: TagCraft asks for the password.)

**Text on the page looks slightly different from my PDF viewer** – TagCraft's page view
is for finding and selecting content; small font differences don't affect the tags.

**Greyed-out buttons** – most buttons need an open document; some need a selected tag
(for example Delete, Up, Down, and **Table** on the Viewer tab, which needs a Table tag or a
tag inside one). The **AI** box under the checker stays grey: those checks would send pages
to an online AI service, and TagCraft doesn't.

---

## 16. Licence

TagCraft is open-source software under the **Apache License, Version 2.0**. You may use,
copy, change and share it, also commercially, under that licence's terms. It comes with no
warranty. There is no licence key, trial period or watermark, and it never needs to go online
to be activated.

The source code and the full licence text (the `LICENSE` file) are at
<https://github.com/BlindCraftTeam/tagcraft>.

TagCraft is built with open-source parts that keep their own licences:

| Part | What it does in TagCraft | Licence |
|---|---|---|
| egui and eframe | The user interface | MIT or Apache-2.0 |
| lopdf | Reading and writing PDF files | MIT |
| hayro | Drawing PDF pages, standard font widths | Apache-2.0 or MIT |
| read-fonts | Reading installed fonts for Embed Fonts | MIT or Apache-2.0 |
| WordCraft and its craft-libs libraries (ArtCraft Team and the WordCraft contributors), with Krilla | Reading Word files, laying out their pages and writing the PDF | MIT or Apache-2.0 |
| Hyphenation lists: English (Moby Hyphenator II, Grady Ward), German (Deutschsprachige Trennmustermannschaft), Italian (Claudio Beccari), Polish (Hanna Kołodziejska, Bogusław Jackowski, Marek Ryćko), Portuguese (Pedro J. de Rezende, J. Joao Dias Almeida, Leonardo Araujo, Aline Benevides) | Breaking a Word file's long words at the ends of lines | English: public domain; German, Italian, Polish: MIT; Portuguese: BSD 3-clause |
| TeX hyphenation patterns (hyphenation.org) for 41 more languages, by the authors named in `vendor/wordcraft-licenses/hyphenation-LICENSES.txt` | The same | MIT, LPPL, BSD-style and free notices; Hungarian (Bence Nagy): MPL 1.1; Latvian (Janis Vilims): LGPL 2.1 |
| Czech hyphenation patterns (Petr and Ondřej Sojka) | The same | MIT |
| Map outlines from Natural Earth (naturalearthdata.com) | Drawing the map charts of Word files | Public domain |
| Armenian, Indonesian, Macedonian, Malay and Romanian hyphenation patterns, made from the words of the English Wiktionary by its authors | The same | CC BY-SA 4.0 |
| resvg, usvg and tiny-skia | Drawing the SVG pictures of Word files | MIT or Apache-2.0, BSD 3-clause |
| Carlito (Łukasz Dziedzic) | Built-in font for Word files set in Calibri, on a computer without it | SIL Open Font License 1.1 |
| Caladea (Huerta Tipográfica) | The same for Cambria | Apache-2.0 |
| Source Sans 3, Source Serif 4, Inter and JetBrains Mono | Fonts built in with WordCraft, for text whose own font this computer lacks | SIL Open Font License 1.1 |
| Phosphor Icons | Toolbar pictures | MIT |
| Tesseract OCR 5.5.4, its English language file and GlyphLessFont | OCR Text in Images | Apache-2.0 |
| Leptonica 1.87.0 | Image library used by Tesseract | BSD 2-clause |
| ureq, rustls and ring | Downloading more OCR languages | MIT, Apache-2.0, ISC |
| pulldown-cmark | This manual inside the app | MIT |
| serde_json, image, rfd and their dependencies | Settings, pictures, file dialogs | MIT or Apache-2.0 |

In the app, **File › License Information** shows the same list.
