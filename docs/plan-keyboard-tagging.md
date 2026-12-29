# Plan: tag PDFs and fix forms from the keyboard

Goal: a blind person can tag any PDF by hand, and make its forms accessible, with only the keyboard and a screen reader. That way they don't have to rely on automatic tagging or on someone sighted.

Each step below works on its own, gets tested with Orca and NVDA, and can ship as a release.

Calls marked *(my call)* are suggestions, open to change.

## What we build on

- **Page items.** Every page is already read into items (`content.rs`). Each item has its kind (text, picture, line or shape), its text, place, font size, whether it's bold, and its tag or artifact.
- **Lines.** Tag Text Automatically already joins text pieces into lines in top-to-bottom order (`autotag.rs`, `lines_of`).
- **Tagging.** Tag Selection already tags a set of items, and moves content that is already tagged (`model.rs`, `tag_region`). It only picks the items with a mouse box.
- **Tags for annotations.** Link annotations already get tags (`extra.rs`, `link_toc`), and the parent tree is rebuilt for annotations (`model.rs`). Form fields use the same mechanism.
- **The checker.** It already finds untagged fields, fields with no name, and pages whose Tab order doesn't follow the tags. One fix already sets that Tab order (`tools.rs`).
- **The keyboard model.** The tag tree's keys, Ctrl+Space selection, announcements and dialogs are already in place, and the content list reuses them.

---

## Step 1: The Content list (reading only) — built, 2026-12-19

A new **Content** tab on the right, next to Properties *(my call: the tag tree and the content can then be open side by side, and a sighted helper can follow along)*.

- It's a tree, one Tab stop, with the same keys as the tag tree:
  - Each page is a branch, and each page holds its lines, pictures and form fields.
  - Right arrow opens a line into its pieces, for when one word needs a different tag.
- **Order:** the order the file draws its content, which is the reading order most programs write (two columns come out right). Step 3 adds other orders for files that draw out of order *(my call)*.
- **Lines for untagged text.** PDFs often store a word or a single letter as one piece, so pieces are joined into lines. **Tagged text is grouped by its tag**, so a tagged paragraph is one entry, and Right opens it into its lines *(my call)*.
- **How an entry reads:** its text first, because that's what you're looking for, then the tag, then how it looks and where it is *(my call)*:
  - "Annual Report 2026. Untagged. Large, bold, top of page."
  - "The year began with… P tag. Middle of page."
  - "Picture. Untagged. Large, middle of page."
  - "Page 3 of 12. Artifact. Small, bottom of page."
- **Filter:** All content, Untagged content, or Artifacts. All is the default, and each page says how many of its entries are untagged *(my call)*.
- **Drawn lines and shapes** are left out by default. Each page shows them as one entry ("14 lines and shapes"). A setting shows them.
- **Linked to the page and the tag tree:**
  - The item you're on is outlined on the page, and the page scrolls to it.
  - Choosing a tag in the tag tree takes the list to that tag's content.
- **Text with no readable letters** (fonts without a character map) reads "Text that can't be read". This leads into OCR in step 3.

**Found while building:**
- Words that were run together in some PDFs ("networksareeasiertooptimize"): TagCraft now counts a gap of more than 0.16 em as a word space (it was 0.25 em). This also helps the checker, the tag tree and the MCP server, and TagCraft's behaviour tests still pass.
- The checker counted artifacts that carry an MCID number as untagged content (183 false findings on the IRS W-9 alone). Fixed.

**Done when:** every item on the test PDFs can be reached and heard with Orca and NVDA, at 100% and 200% text size, in light, dark and high contrast.

## Step 2: Tag from the Content list — built, 2026-12-19

- **Select:** Shift+Up/Down selects a run of items, and Ctrl+Space adds one item, the same as in the tag tree.
- **Tag as…** (Enter, or a button) opens the Tag Selection dialog with the chosen items.
- **Where the new tag goes.** By default it goes in reading order: right after the tag that holds the content just before it. So the tag tree stays in order without you having to think about it. The dialog still offers inside the selected tag, after it, or at the end.
- **Quick keys** while the list has focus *(my call, to test with both screen readers)*:
  - 1 to 6: heading level
  - P: paragraph
  - A: artifact
  - L: list
  - F: figure
- **After tagging:**
  - It says what happened and moves to the next untagged item: "Tagged as H1. Next: The year began with… 41 untagged items left on this page."
  - Undo takes it back, as now.
- **Lists:** tagging several lines as a list makes a List tag with one List Item per line, and bullets or numbers become labels.
- This removes "Tag Selection needs a mouse" from the accessibility statement's limitations.
- **Also built:** Space chooses one entry, and the Tag as… and Mark as artifact buttons sit under the list. Chosen entries are shaded on the page. Box tagging (Tag Selection) can now place its tag in reading order too.
- **One page at a time** *(my call for now)*: content chosen on two pages is refused with a message. A paragraph running onto the next page becomes a paragraph on each page. Joining them into one tag across pages belongs in step 3.
- **Artifacts** can't be tagged straight from the list yet: Remove Artifacts first. Step 3.
- **Found while building:** in a PDF with no tags, Tag Selection put the second tag inside the first (it was already in 0.2.0). Fixed: the first tag now makes a Document tag to hold everything.

**Done when:** a test document can be tagged from scratch with only the keyboard, the checker passes it, and the result reads in the right order in a PDF reader with NVDA.

## Step 3: Make it smart — built, 2026-12-19

- **Suggestions:** each untagged item says what Tag Text Automatically would make it ("looks like a heading: larger and bold"). One key accepts the suggestion.
- **Reading order:** spot two-column pages and read down each column in turn. Say when the file's stored order doesn't match what's on the page.
- **Where things are:** words like "left column", "header" or "footer". Text repeated at the same place on every page is offered as an artifact for all of them at once.
- **Pictures:** tagging a picture as a Figure asks for its alt text straight away.
- **Text that can't be read, or pictures of text:** OCR just that item and use the result as its text (ActualText).
- **Decoration:** one key marks every drawn line and shape on the page as an artifact.
- **What was built:**
  - suggestions (S accepts one; Tag as… starts with it);
  - running headers and footers found on many pages (Shift+A marks every copy);
  - an Order choice with a warning for pages drawn out of order (a gap down the page splits the columns);
  - alt text asked for after tagging a Figure;
  - O for OCR of chosen pictures and unreadable text, with focus back in the list afterwards;
  - one tag across two pages;
  - artifacts tagged straight from the list (the rest of the artifact stays one).
  - Decoration was already covered: A on the "lines and shapes" entry marks them all as artifacts.
- **Found while building:**
  - the heading rule now follows "large" (1.15 times the body text) rather than Tag Text Automatically's 1.2, since sections in LaTeX papers sit right at 1.2;
  - list items need their bullet or number as a separate piece;
  - control characters from unmapped symbols are no longer read out;
  - focus came back to nowhere after any OCR run; it now returns to where OCR was started.

## Step 4: Fix the form fields a PDF already has — built, 2026-12-19

- **Fields in the Content list**, in their place on the page: "Text field, no name, next to: First name:". Field types: text box, checkbox, radio buttons, drop-down, list, button, signature.
- **Name from the label.** One key gives the field the name of the text beside it: on its left, above it, or for checkboxes on its right. This sets the name screen readers read (TU).
- **Name every field at once.** A tool names every field from its label, puts every field that is in no Form tag in one (also the fields that had a name already), then opens the list filtered to form fields so each name can be checked and corrected.
- **A formula is no heading** (2026-12-27). Larger text with no word of four letters and fewer than 55 letters in a hundred characters ("1 dca 8(x) t(x)") is suggested and tagged as a paragraph. My calls: both numbers.
- **Large lines that read on are a paragraph** (2026-12-27). Headings of one size one under the other, none ending in a stop, become one paragraph; a short line over them stays their heading. My calls: three lines or more, more than 120 letters, lines up to 2.5 times their size apart, a heading line less than half as wide as the next.
- **Fields side by side with one name** (2026-12-27). Name every field sets fields of one kind on one line that got the same name apart: boxes to tick by the nearest words on their left that are no other box's answer, else all of them by the words over their columns; a row of three or more fields to write in after one label, with no words between them, takes the label under each column's words. Only when every field of the set gets words of its own. Names still used more than once on a page are listed. A box that stands inside its own words takes them as its label. My calls: words on the left within 220 points and with two letters or more; column words within 120 points, level with each other, none standing twice in its line, none another field's name; three fields for a row.
- **A caption on the field before words beside it that are not level** (2026-12-27). For a field to write in, words on the left whose middle is more than 0.35 of the field's height above or below the field's middle give way to a text that starts at or after the field's left edge and sits less than 0.6 of its height over it. My calls: both limits.
- **Row headers under column headers** (2026-12-27). A table drawn with lines that has column headers also gets its first column as row headers (TH, scope Row) when each row starts with words of its own, no two rows start alike, and every other cell under the headers is a number or empty. My calls: three columns or more, two rows or more.
- **Found reading the W-9, the I-9 and the W-4 line by line** (2026-12-27):
  - A number (two digits at most) or one capital letter before a long dash is a list's marker ("2—The United States", "B—"; `lists.rs`): the W-9's exempt payee codes 1 to 13 and FATCA codes A to M are lists now.
  - A list's first item alone at the foot of a page is a list when the next page starts with the marker that follows it (the W-9's "1—" on page 3, "2—" on page 4): `find` is given the next page's first marker.
  - An item's line that starts with a small letter goes on, whatever the line before ends in ("... for U.S. / federal tax purposes") or however short it was; a list item's sentence can go on over a page break as a paragraph's can.
  - Lines right under an item that look like a new paragraph at the margin are the item's text when the list's next marker follows right after them (the W-9's "1. Interest, dividend ... / You must give your correct TIN ... / 2. ...": item 1 was left out of the list before).
  - A note that starts with a small raised number (under 85 % of its text's size) or a star, after a line that ends a sentence, is a paragraph of its own (the W-9's notes under its tables, read as one run before).
  - A part's bold name at the start of a line that ends in a colon, with plain (or smaller) words after it, is cut off as a line of its own and is the part's heading (the I-9's "Section 1. Employee Information and Attestation:" and "Section 2. ..."); such a name is no field label though it ends in a colon.
  - A row of headings over columns that the same lines down divide is read a column at a time, each heading with its column (`boxes.rs`, `headed_columns`): the I-9's "LIST A", "LIST B", "LIST C" were all read before the three lists. A joining word on a line ("AND") doesn't stop it.
  - **A hybrid form's names aren't lost with its XFA part** (`forms::remove_xfa`): Keep only the regular form first gives each field without a name the one the XFA part holds for it, and says how many. Before, removing the part first left the 1040's 207 fields to be named from the words on the page ("OMB No. 1545-0074", "See separate instructions" three times). My call to do it without asking: the names are what PDF/UA needs, and nothing is taken away.
  - Name every field tells the names that more than one field of a page has also when the fields came with them (the 1040's "Last name." twice, the SF-15's "Check Yes" seven times); it only told those it gave itself. Groups of radio buttons that share a name on a page are told too (the SF-15's four groups named "RadioButtonList"). Later the same day, after the owner's "stop hiding work and do it": Name every field gives fields that share a name on a page names of their own (`contentlist::name_fields`): the words beside each when they differ, else "name, after" the nearest field before it with a name no other has, else "name (2 of 3)"; radio groups take their questions and their blank choices the text beside them. The wording of the three forms and the limits (three letters, 400 letters) are my calls.
  - The bold first line of such a column's heading is a heading ("LIST A", "LIST B", "LIST C" are H2 under the page's H1, and "For persons under age 18 ..." H3 under LIST B): `boxes::Part::heads`.
  - A new sentence after a gap of half a line or more in an item's text is a paragraph of its own inside the item's LBody (the I-9's List C item 7: "For examples, see ..." and "The Form I-766 ..."; the SF-15's "Documentation of ..." titles and the text under each).
  - Leader dots are artifacts (2026-12-27, after the owner's "stop hiding work and do it"): a run of three dots or more drawn in pieces of their own, on a form's rows and in a table of contents, is marked as an artifact, and each piece of that line is marked by itself. Dots drawn in one piece with words ("IF the payment is for . . .") are text and stay. Three dots is my call.
  - Window Colours (2026-12-27): a button on the Viewer tab shows the page in the window's colours (`render::in_colours`: by lightness, between the palette's text colour and its field colour), kept in settings.json as `page_in_window_colours`. Off at first, and by lightness and not by hue: my calls. Check: `checks/page-colours.sh` in the a11y tools.
  - Stacked layout in a narrow window (2026-12-28): under `MIN_LAYOUT.x` (600 points) `App::narrow` is set and the parts are laid out under each other (`side_panel`, `row`, `table_area`, `fitted` in `src/app.rs`); panels keep their names, so focus stays; dialogs (`dialogs::show`), tips and the manual's window are no wider than the window; side panels get the width they were given back when the room changes (`keep_side_width`; before, a panel squeezed by large text stayed narrow). Demo views for every dialog (`TAGCRAFT_DEMO`), and `TAGCRAFT_WINDOW=WxH` for a first size in picture mode. Checks in the a11y tools: `narrow-fits.sh`, `narrow-focus.sh`, `narrow-shot.sh`. The heights 320, 420 and 420 points for tree, panel and page are my calls. Tables in dialogs and the page scroll sideways in their own area: my call (WCAG 1.4.10 leaves out what needs two dimensions).
  - Heard in Adobe Reader with NVDA (2026-12-28, the I-9's page of lists tagged by TagCraft): headings at levels 1, 2 and 3, "list with 6 items", the lists inside items, and the paragraphs inside List C's item 7. Found there and fixed: a link's description (`Contents`, which Reader reads as the link's name) got a space between two pieces that go straight on ("Section 1 3" for "Section 13", its 3 in another font); `tools::tag_links` now joins such pieces.
  - Seen in what Adobe Reader gives screen readers for the SF-15 tagged by TagCraft (2026-12-28): its four Yes/No groups were "RadioButtonList (1 of 4)" and so on, because once the text is tagged the "1." before a question is a piece of its own and was taken for the question. A bare number or letter is no question now (`forms::question_for`), and each group takes its own question when it has one (the others keep their number; before, one group without a question left all of them numbered).
  - **The XFA part's version check goes with it** (`forms::drop_xfa_version_check`, 2026-12-28): a form made with an XFA part carries three document scripts ("!ADBE::0100_VersChkStrings", "…VersChkVars", "…VersChkCode_XFACheck") that tell the reader the form "requires a newer version" of Adobe's program when the XFA part can't be shown. After Keep only the regular form that message is false, so those scripts are removed with the part; any other script the form has stays. Seven of the ten test forms had them (ar-11, f1040, f4506t, fw4, fw9, sf15, va-21-526ez); after the tool each has none, and its check and fields are as before. My call to do it without asking: the window already says the tool removes the part "with any calculations or scripts it holds".
  - Heard by Tab in Adobe Reader with NVDA (2026-12-28): on the SF-15 and the W-9 tagged by TagCraft, each of ten Tab presses moved to the next field and NVDA said its name, kind and state ("1. Enter name (Last, First, Middle), edit, blank"; "3a. C corporation.: 2, check box, not checked"). The whole of what Reader gives screen readers for the W-9 was read too: 593 entries, 25 headings with a level, 4 tables, 8 check boxes; the only rows of dots left are the four that are drawn in one piece with words ("IF the payment is for . . .").
  - Left as they are, my calls: the W-4's "9 Enter: . . . 9 $" is read before the amounts between its braces.
  - My calls: two digits or one capital for a dash marker, the 85 % for a raised number, four lines of text for a headed column and three for a heading, three letters for a joining word.
- **Found reading the AR-11, the 4506-T and the two papers line by line** (2026-12-27):
  - A heading over a row's label is no margin text (`boxes.rs`): two lines at the left, the lower one level with a line at the right, under a line at the right that stands above them both (the AR-11's ZIP lookup link, read after "Previous Physical Address / Street Number and Name" before).
  - A sentence under a short line starts a paragraph when that line had room for the sentence's first word and ended in a letter or number (the 4506-T's address, then "Do not send the form to this address."; the SF-15's "PRIVACY ACT AND PUBLIC BURDEN STATEMENT").
  - Bold fonts whose names don't say bold are bold: URW Nimbus "Medi", "Demi", TeX's "CMBX", "CMB10", "CMSSBX", "SFBX". Both papers' bold was missed before, so their run-in paragraph starts ("Shortcut Connections.") were joined to the paragraph before.
  - A bold line that starts with a section's number of two parts or more and then words is a heading, one level down per part ("3.1" H3, "3.2.1" H4 before the levels are closed up).
  - A short line all in bold (60 letters at most) after a sentence in plain letters is a paragraph of its own ("MS COCO").
  - A caption ("Figure 3.", "Fig. 3", "Table 2") stays one paragraph, bold words at a line's start or not; a sentence goes on past a caption at the top of the next column, and the caption is read after it.
  - My calls: the 1.5 pt for "level", half a letter's height of room, four words for a sentence, 80 letters for a numbered heading, 60 for a bold line, the font name list.
- **Bold section lines are headings** (2026-12-27). A line set all in bold, in the text's own size, that starts with Section, Part, Chapter, Appendix, Article or Step, then a number (digits, Roman, or one capital letter), then more words, is tagged H2 (the levels are then set as for all headings). The Content list suggests the same. My calls: the six words, and that a number alone ("Part 3") is not enough.
- **Larger lines under the title** (2026-12-27). On the first page, larger lines that follow the title (the largest heading) one after another become paragraphs when they stand over no text of their own, or are set closely under the line before. My calls: fewer than 60 letters of text down to the next heading as large; closely means less than the line's own size apart.
- **A sentence over a page break** (2026-12-27). The first paragraph of a page that starts with a small letter goes into the tag of the last paragraph of the page before, when that one (above the page's foot) ended without a stop. My calls: the foot is the bottom 8 % of the page, the paragraph before has more than 30 letters, and both are set in the same size.
- **Two blocks side by side in a form's head** (2026-12-27). Lines stacked closely in two blocks that stand beside each other (a form's name in the middle, its number and date at the right) are read one block after the other, left block first. My calls: lines no more than 1.6 times their size apart, the blocks at least 20 points apart, two lines or more in each, beside each other for more than half the shorter one's height, nothing to fill in at their height, no drawn line between a block's lines.
- **Where a field's Form tag goes** (2026-12-27). After the tag of the text that labels it; inside the list item when the label is an item's text or its number; after the Form tags of the fields read before it that stand there already, so two fields after the same words keep their order. Of several texts with the label's words, the one nearest the field counts. My calls: a text that labels a check box or radio button is not a text field's label when it lies more than 30 points to its left; a text on the left more than 2.5 times as tall as the field gives way to words just above the field. A field nothing else names takes the text whose lines it stands in, else the nearest text on the left of its line at any distance (my call too).
- **Tag it.** Each field gets its Form tag right after its label in reading order. This is what the checker asks for.
- **Tab order:** set every page so Tab moves through the fields in tag order (the existing fix).
- **Radio groups and checkboxes:** the group is named with the question, and each button with its answer.
- **Required and format help:** "required" and hints like "date as month, day, year" are added to the name, so they're read aloud.
- **From the Checker:** a key on a form field finding jumps to that field in the Content list.

**What was built:**
- fields in the list, with a Form fields filter;
- N and the Form Field dialog;
- Name every field;
- radio groups named by their question, and blank choices renamed after the text beside them;
- the Checker jump;
- names taken from a hybrid form's XFA part (spoken text, tooltip or caption), which covers every field on the IRS forms we tested.

Help such as "date as month, day, year" is typed into the name in Form Field rather than added on its own *(my call: forms rarely say it in a form TagCraft can find)*.

**Done when:** the test forms pass the checker's form checks, and each field reads with its name, type and state when filled in with NVDA in a PDF reader.

## Step 5: Forms that only look like forms — built, 2026-12-19

- **Spot the blanks:**
  - underscores ("Name: ______");
  - empty boxes drawn on the page;
  - box characters (☐);
  - empty table cells next to a label.
- **Make real fields** from them, each named from its label. The blank gives the field its place and width, so no mouse placing is needed.
- **Or keep it a printed form:** tag the blanks as print fields (PrintField), so a screen reader says "First name, blank text field".
- **Forms laid out as tables:** each box is named from its row and column ("Owns a car: Yes").
- **XFA forms:** say plainly that they can't meet PDF/UA. Where the file also has a regular form, offer to keep only that.
- Calculations and scripts in a form are left as they are.
- **What was built:**
  - blanks found and listed beside their labels;
  - M, Make a Form Field, and Make fields from every blank (fillable, or printed with PrintField attributes);
  - boxes in table-like forms named "row: column";
  - XFA forms said plainly, and Keep only the regular form for hybrids.
- **My calls:**
  - pages with fields that came with the form aren't searched for blanks;
  - a drawn line counts only with a label just before it and room above it;
  - a box counts only with a label beside it, or a row label and column heading, and not touching other boxes (chart cells do).
  - This keeps false finds to a handful in figures across all the test files.
  - Fields TagCraft makes carry an annotation name (NM) starting "tagcraft-blank-", so they don't stop the rest of the page's blanks being found.

## Step 6: The same for assistants (MCP) — built, 2026-12-20

- New MCP tools: read a page's content items, tag a set of items, and name a form field.
- Assistants can then do the same work, or help a blind user do it. Accessible PDFs are also easier for AI to read.
- **What was built:**
  - `list_content`: the Content list as text, each entry with an id ("3:12"), its tag, look, place and suggestion; one page, a filter, and column order;
  - `tag_content`: a tag type, a list, an artifact or the suggestion, in reading order; alt text for a Figure; every copy of a running header or footer;
  - `name_field` and `name_all_fields`, with the names given listed to check;
  - `make_fields` for blanks, fillable or printed;
  - `keep_only_regular_form` in `run_tool`, and the form's counts in `document_info`.
- The window and the MCP server now tag, name and make fields through the same code (`Listing` in `contentlist.rs`), so they follow the same rules.
- **My calls:**
  - ids are "page:item", as the Content list knows entries;
  - after a tool that can renumber content (`make_fields`, OCR, Insert Spaces, Undo, the repair tools), ids are refused until `list_content` runs again, so a stale id can't hit the wrong item;
  - `make_fields` needs the blanks' ids: lines and boxes in charts can look like blanks (5 false finds in one paper);
  - no choice of where a new tag goes: always reading order.
- **Found while testing on the 13 test PDFs:** "mark as artifact" leaves drawn shapes that carry an MCID no tag points to (56 on page 1 of the IRS 1040, also on the W-4). The window's A key goes through the same code, so 0.5.0 has it too. Fixed: a marked sequence no tag points to becomes an artifact when everything in it that shows was chosen (a sequence that also holds other content is left as it is). On the test forms every shape is an artifact now, and PDF/UA errors drop (1040: 466 to 211; SF-15: 711 to 308; VA 21-526EZ: 89 to 16).
- **Fixed after 0.6.0 (2026-12-21):** charts and diagrams drawn as form XObjects (7 in the ResNet paper) couldn't be tagged as a Figure or an artifact from the list, came as about 50 entries each, and their axes were offered as blanks to fill in. Now each is one "Drawing" entry with its words, tagged at the page's Do; a part chosen alone gets its form flattened first (one undo step, put back if the pieces don't match). **My calls:** a form is a drawing when it draws lines, shapes or pictures, has no piece of text seven words long, and covers less than 60% of the page, so a form holding a page of text stays text; a drawing with words looks like a Figure, one with none like decoration.
- **Released in 0.6.1.** Then the owner asked to close every gap. Found by hearing results in Acrobat Reader with NVDA (the Testing section's last check, never run before) and by testing each fix on the 13 PDFs plus a made report with charts:
  - **Charts drawn straight onto the page** are one Drawing entry too. **My calls:** a cluster of shapes (6 points apart at most), 50 by 40 points or more and under 60% of the page, partly in colour, with little text inside (a table or form holds text in its cells); labels within 24 points, and a legend's swatches in the chart's colours within 80 points, join it. **Since 2026-12-26** a black-and-white or grey one is a Drawing too, when it holds curves or slanted lines, or three bars or more of one width and different lengths; a ruled form or table has neither, so its fields stay listed.
  - **Figures, Formulas and Forms** that TagCraft makes get Placement Block among blocks, and Figures and Formulas their bounding box (PDF/UA errors and warnings on every Figure tagged from the list before).
  - **Tag Links** (new tool): each link annotation into a Link tag inside the tag holding its text (288 errors on the ResNet paper before).
  - **Tag Text Automatically** wrapped whole text objects, so a LaTeX page's title, authors and abstract became one H2. Now it marks each line, reads two columns a column at a time, takes the Content list's suggestion for each line (headings, artifacts for page numbers and margin stamps), places tags in reading order among fields and figures, splits table rows into cells (cells lining up down three rows or more), and adds a space at line breaks (Reader read "plantedand").
  - **Reading order:** tagging from the list in file order ignored Form tags, so labels tagged after their fields came after all the fields. Fixed with the list's own order.
  - **OCR** left a picture inside a form XObject untagged under its text. Fixed.
  - **Checker:** a Quality warning for a tag's lines that end with no space before the next line.
  - **Embed Fonts (owner, 2026-12-22: "We need to see what fonts it is looking for and embed that font if it is in the system and if it is not then we need to let the user know what font they need and or ask them what font they want to replace it with"):** Font tab button and find_fonts / embed_fonts over MCP. Each unembedded font is looked for among the installed fonts by its own name (subset prefix, spaces, hyphens and commas ignored, so "Arial,Bold" finds Arial Bold); a missing one is named, with the installed fonts that could stand in for it, best fit first (characters missing, then widths that differ, then the nearest name). Nothing stands in for a font unless the user picks it. The font is cut down to the glyphs its encoding can show (glyph numbers kept; an accented letter keeps its parts); the PDF's widths stay. TrueType goes in as FontFile2, CFF as Type1C, Type 0 Identity fonts as CIDFontType2 when the installed copy's glyph numbers match the text. Fonts form fields type with go in whole. Checked with veraPDF: no font rule fails after embedding on the test files; a font picked whose widths differ fails 7.21.5, as the dialog warned. **My calls:** widths within 1/1000 em match (veraPDF's tolerance); a symbol font is only matched by a symbol font; CID-keyed CFF fonts (Chinese, Japanese, Korean OpenType) aren't offered for a simple font. **Type 0 fonts (2026-12-23):** any character map (Identity, Adobe's predefined maps through hayro-cmap, or the PDF's own); the text of each CID from ToUnicode or the collection's Adobe map; the installed font's glyph for that text, with TrueType outlines (CIDFontType2 with a CIDToGIDMap) or a CID-keyed CFF font (CIDFontType0C, cut to the glyphs, each under the PDF's CID). CID fonts of PostScript outlines become TrueType or CID-keyed CFF the same way. A horizontal and a vertical font sharing a CID font are embedded together; vertical writing gets the face's vert forms. Chinese, Japanese and Korean suggestions rank fonts with every glyph, then the region's faces, then the style. Checked in Acrobat Reader (Noto Serif CJK JP as CFF, MS Gothic as TrueType, both directions). Reader needs its Asian Font Pack to read predefined CJK maps at all, embedded or not. **My calls:** a name-keyed CFF font isn't used for a Type 0 font (it may build accents with seac, which a CID-keyed font can't); fonts used only for invisible text aren't listed (veraPDF exempts them).
  - **Checker:** glyph widths in the font dictionary and the embedded font program have to agree (PDF/UA-1 7.21.5, as veraPDF checks it). Agrees with veraPDF on all 85 test files.
  - **Checker, 2026-12-23:** the embedded font has a glyph for every character the text shows (7.21.4.1 test 2); CIDSet and CharSet list exactly the glyphs the font has (7.21.4.2), with Fix Font Glyph Lists to remove a wrong one; a Type 0 font's collection agrees with its map's for predefined maps too, with the Supplement compared the way the standard says (it was reversed); fonts used only for invisible text aren't asked to be embedded, and fonts in form-field appearances are checked. Agrees with veraPDF on all 81 test files across 7.21.3.1, 7.21.4.1, 7.21.4.2 and 7.21.5.
  - **Orca:** AccessKit passes labels on as AT-SPI relations both ways (vendor/accesskit_atspi_common), so a dialog's name is read alone ("Embed Fonts dialog", "Form Field dialog").
  - **Drop-down lists** (found with Orca on the new dialog): egui closed a list only on mouse clicks, so choosing with Enter left it open, and focus was lost when it closed. Every list in TagCraft now closes on a choice and gives focus back to its button.
  - **Tables (owner, 2026-12-22: "Tables create one of the biggest accessibility issues so why would we wait?"):** T in the Content list (and Table in Tag as… or a box, and tag_content "table") builds Table › TR › TH/TD from the chosen lines, columns from the gaps running down through every row, first row TH with Scope Column, then opens the Table dialog. Tag Text Automatically builds a table from a run of rows it splits into cells (plus the line above as header row when it is one). Text one TJ draws across a column gap is cut there first, without changing what the page shows. **My calls:** a run is a table only with 3+ split rows, 2+ columns, cells of 6 words / 40 characters at most, at most a third empty, under a quarter starting with a little word ("and", "the"); the first row is headers unless it holds numbers and isn't bold; cells line up by left, right or middle within 2 points. On the test files: 8 tables in the ResNet paper, 1 in the Transformer paper, 2 in the made report, none in the typed NASA report. Heard in Reader as table › row › column header with NVDA's tree; T checked with Orca and NVDA.
  - **Lists, links and ruled tables (2026-12-26, owner: "work through this list until everything is done"):** Tag Text Automatically makes lists (`lists.rs`: bullets, or numbers and letters that follow each other; an item's text goes on in the next lines; lists inside items; ListNumbering from the markers), puts each link's text in its Link tag, and reads tables from their drawn lines (`ruled.rs`: header cells, cells over several rows and columns, wrapped rows, two tables under one set of lines, tables next to each other). Text whose tags were removed can be tagged again. **My calls:** a form's grid (cells holding fields or blanks) is left alone; stars and arrows in a form aren't bullets; a word of four letters or more is never a number. Compared with the pages of two LaTeX papers (4 and 15 tables, 40 and 50 references), a made report, a typed report and nine government forms: every table in the papers and the report has its rows, columns and header cells. veraPDF finds no table or list errors in them.
  - **Forms drawn in boxes (2026-12-27):** Tag Text Automatically reads a form a box at a time (`boxes.rs`: rows from the lines across, boxes from the lines down, words in the margin beside the rows), and in a box each question, each numbered row, the words beside each box to tick and each label over its own field are paragraphs of their own. A table cell's lines are read from the top when the file draws them in another order; two grids with a title between them are two tables; lists set side by side in one frame (the I-9's Lists A, B and C) are read as lists, each under its own heading; a row's number at the foot of a page is no page number; rows of dashes and the slashes in a date box are artifacts; a gutter between columns is put in the middle of its gap. A heading runs over its lines until it ends, a whole sentence in larger letters is a paragraph, and a sentence goes on over its lines beside a box to tick, before a closing colon and across a change of size. A sentence that goes on at the top of the next column stays in its paragraph; a form's name at the foot of a page is no heading; a long dash alone between a number's boxes is an artifact. A bold start after the end of a sentence starts a paragraph, and a line goes on after one made taller by a large sign. The bold first words of a first page with no larger text are its title (H1). Words in a margin that no line across reaches ("Sign Here" beside the rows to sign) are read before those rows. **My calls:** all the limits in `boxes.rs`, `come_apart` and `rules_only`; braces as artifacts; a cell's lines are put in order only on pages with fields. Compared on ten forms and four documents after every change; what Acrobat Reader gives NVDA was listed for the I-9, the VA 21-526EZ and the 4506-T (`checks/reader-tree-nvda.ps1`), and NVDA's reading of the SF-15 in Reader was logged (`checks/reader-doc-nvda.ps1`).

---

## Testing

- **Test files.** We have no form PDFs yet. We'll make our own for each case:
  - clean;
  - two columns;
  - text with no character map;
  - forms with labels on the left, above, and in tables;
  - radio groups;
  - checkboxes;
  - drop-downs;
  - a form that only looks like a form;
  - XFA.

  We'll also use real-world PDFs (see the questions below). Every change is measured on all of them, not one.
- **In TagCraft:** automated tests on the test files for each step, and the checker run on the result.
- **Screen readers on TagCraft:** real key presses with Orca on Linux and NVDA on Windows, for every new keyboard part.
- **Screen readers on the result:** the fixed PDFs opened in a PDF reader with NVDA, to hear them the way a reader will.
- **Docs:** each step updates the manual's key table and the accessibility statement.

## Open items found along the way

- **NVDA said "level 1" for every tree row on Windows** (tag tree, checker and Content list): NVDA ignores UI Automation's Level for tree items and counts the tree items a row sits inside, and the rows were a flat list. Fixed: each row now sits inside its parent row for screen readers (with stand-ins for parent rows scrolled out of view). NVDA says level 1, 2, 3.
- **At 200% text** the window didn't fit: the page view was squeezed out, and Search Tag overlapped the tag panel (since 0.2.0). Fixed: the side panels take a share of the window, the untagged-document help scrolls, and the Content list leaves room for its buttons.
- **Trees now say each row's place** ("3 of 12") in NVDA. AccessKit took a row's total from its parent row, so the patched copy uses the row's own.
- **Orca's table commands in the checker's results** said "Not in a table": they start from the cell that has focus, and focus was on a whole row. Fixed 2026-12-27 on Linux: each row is a table row and its first cell takes focus, so Alt+Shift with the arrows moves by cell and says the column's header and "Row 3, column 2". Heard with Orca. Tabbing into the results reads the first row without its count; the arrow keys read each row with it. Windows and the Mac keep rows inside rows, which NVDA needs for levels. My call: the Linux-only form.
- **Orca, after Enter on a tagged entry**, also read the tag tree's newly selected row. Heard again 2026-12-27 with Orca 51.2 on the sample document: it says only "P tag selected in the tag tree."

## Decided (2026-12-19)

- **Real-world test PDFs** come from the web, government forms included. The owner doesn't have problem PDFs on hand.
- **A PDF reader in the Windows VM:** install whatever is needed. Install Adobe Acrobat Reader without the extra software its installer offers.
