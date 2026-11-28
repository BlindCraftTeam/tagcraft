# TagCraft – mechanics sheet (rebuild of axesPDF 2.5.3)

## How the original was read

Note on tools: `core_target_open` opens `axesPDF.exe` as a managed (.NET) target, and Ghidra finds
0 native functions in it, so `native_strings_find` returns no matches and `native_function_pseudocode`
answers "function_not_found" (tried at 0x06003248). Its code is CIL bytecode; the addresses below
are .NET method tokens read with `managed_members_list` and a CIL disassembler.

`axesPDF.Setup.2.5.3.exe` is a WiX Burn bundle; its attached container holds `axesPDF.Setup.msi`,
whose cabinets hold `axesPDF.exe`. That file is a **.NET Framework 4.8 IL-only assembly** (no
native machine code: Ghidra/`native_functions_list` finds 0 functions, so `native_function_pseudocode`
does not apply). The code was read as .NET IL instead (`managed_members_list` + own disassembler).

It is protected with .NET Reactor; three layers had to be undone to read it:

1. **Hidden calls.** Calls go through proxy delegates (`ldsfld <proxy field>; call X::h8GdOZNHvBx`).
   The map field-token → method-token lives in resource `Xe6NWWD8NWJbguB86t.5ZmWQuEwaQtbfKRDQ6`,
   decrypted by `PwIrrVd9MMo570OZuONM.Eop5Yqd9P20vHsxKc7KF::jf0d9ty4d3Z` (0x06003EC2,
   IL_0000–IL_043f). That routine was emulated: 8,817 proxy fields resolved.
2. **Encrypted strings.** `Eop5Yqd9P20vHsxKc7KF::FRRd9paSDTb` (0x06003EC5) + `qQkd9lmh4UK` (0x06003EBB) decrypt resource
   `fL5qEyM6VQ0wQf9N9k.PVaTZ7NOfjT7KcBxNe` (294,828 bytes → 13,206 strings);
   `A7xd9iarZG4(int key)` (0x06003EC6) returns UTF-16 text stored as (length, bytes) at offset `key`. Each call
   site computes `key = c1 ^ c2 ^ <Module>-field`; the 50 module constants were recovered by
   requiring every call site to land on a string (9,923 / 9,923 sites resolved).
3. **Renamed members.** Kept names (`A4.Matterhorn.Properties.Resources::get_Check…`) led to the
   check classes; each class's `get_Id` gives its real check id (e.g. `TextContentHasValidContrast`).

Addresses below are .NET method tokens (the IL "function addresses") with IL offsets.

## Check catalogue facts

| Finding | Source |
|---|---|
| Messages for *tagged/artifacted text ratio*, *missing spaces*, *soft hyphens* and *starts with a lowercase letter* exist in the resources, but **no code reads them** in 2.5.3 — these checks don't run. Removed from the rebuild. | no caller of `Resources::get_CheckFailTaggedArtifactedTextRatio` (0x060035B1), `get_CheckWarnMissingSpaces` (0x06003667), `get_CheckCaptionSoftHyphens` (0x06003514) |
| "Bookmarks present without headings" is never reported; only headings without bookmarks. | OutlineIsPresent `Nsy4p6CoHfMAZSlsqBQX.WJ107ACokVBawrYYmeNA::OnDocumentEnd` |
| A `Document` element that isn't the root is a **warning** (`DocumentNotRoot`), not an error. | DocumentTag `WApP25dCDpVTQ7cAXg5T.P6fDEGdCbAWCNTRt03fY::EXndw2cCbHs` |

## Structure element rules ("Invalid use of …")

Tag sets (static HashSets filled in `CmfiR8NNMCkAOe8QRnRE.wdQijcNNPoBSJZ5d254L::.cctor` 0x06001B51):

| Set | Members | Predicate |
|---|---|---|
| containers | TOC, Table, TR, THead, TBody, TFoot, L, Ruby, Warichu | `FOcNNanYOqD` / `MRLdncY9v3x` |
| heading or paragraph | H, H1–H6, P | `bkPNNKvfA86` / `eMpdnZa69KL` |
| inline | Span, Quote, Note, Reference, BibEntry, Code, Link, Annot, Ruby, Warichu, RB, RT, RP, WT, WP | `Y99NNjOR9Ob` / `HrednVqMABL` |
| grouping | Document, Part, Art, Sect, Div, BlockQuote, Caption, Index, NonStruct, Private | `NCrNN1B2aki` |
| block | H, H1–H6, P, L, TOC, Table | `Wo5NNJXoJAD` |
| illustration | Figure, Formula, Form | `o2sNNtWJoMa` |

Placement enum used by the rules: **Block = 1**, Inline = 2, Start = 3, End = 4, Before = 5
(name→value map `HiUbGRCVGcfWbMuqNAo.Kq6H1GCr5yjaZbgfLor::ukIdK7XFEe` 0x060000E4).

Block/grouping rule (base `emFwkKd1M7B5rTkiSOL9.lnJrsJd1PvNAJdZ5vnFv::EXndw2cCbHs` for Table, H,
H1–H6, Index, L; own classes PTag 0x06003A55, TOCTag, CaptionTag; base
`PfyqpFdJsIlYBd0RXGE2.EAqCtKdJXA1T1DaGaBmN` for Sect, Div, Art, BlockQuote), parent after role mapping:
1. no parent → **warning** "used as root element";
2. parent in *containers* → **error** "Invalid use" (exceptions: TOC inside TOC; L inside L; Caption as first or last child of Table/L);
3. parent in *heading or paragraph* → **warning** "possibly inappropriate";
4. parent *inline* → **warning**, also when the element has Placement Block (the original reports it either way when run under Wine; P inside Note excepted).

Inline-type rule (base `QlOIGed1DJFalnABat9P.LDft8Ad1bHduKxQXyAxq::EXndw2cCbHs`: Span, Link, Quote,
Code, Note, Reference, BibEntry, Annot, Ruby, Warichu, Figure, Formula, Form):
1. no parent → **warning**; 2. container parent → **error**;
3. parent in *grouping* and Placement is not Block → **warning** "PossibleInappropriateUseParagraph";
4. parent in heading/paragraph → fine; 5. parent *inline* and Placement **is** Block → **warning**.

Rule-builder classes (constructor DSL `XhjrN8dMMStXIOmS653E`, tag constants from
`umX1MyCX6lh6GPgUVqGt.gLug92CXAZlpXvg8X48m::.cctor`): LI → parent L; LBody → parent LI; TH/TD → parent TR;
TR → parent Table/THead/TBody/TFoot; TOCI → parent TOC; TBody → parent Table; THead → parent Table,
first child (after an optional Caption); TFoot → parent Table, last child (before an optional Caption);
RB/RT/RP → parent Ruby, Ruby children RB RT or RB RP RT RP; WT/WP → parent Warichu, children WP WT WP.
Part: root → warning, parent Document → ok, container → error, anything else → warning. Private:
container parent → error only. Lbl: root → warning, container parent → error. NonStruct: no rule class.

## Other checks

| Rule | Values | Source |
|---|---|---|
| Heading levels | first numbered heading may be any level; afterwards level ≤ previous or = previous + 1, else error `HeadingLevelSkipped` | `A2BrUTdBqVsA29jULI2n.IwogkZdBQBBYbGeq9pte::OnStructureElementStart` IL_0035–IL_0086 (level = `int.Parse(tag.Substring(1))`) |
| First heading | the first Hn must be H1 (`H1NotFirstLevel`) | `I7JoJYdCxbb6lR2ThDyo.wDxMfndCgF2GbGlaDQsN::OnStructureElementStart` |
| Generated alt text / title | trimmed text matches `(?<DriveLetter>^[a-zA-Z]:\\)\|(?<FileProtocol>^file:/+)\|^(?<Computername>(?![-–—_])[a-zA-Z0-9-–—_]{1,15}(?<![-–—_]))\\\\` or `^(?<AnythingButSpace>[^\s]*)\.(?<Extension>[a-zA-Z0-9]{3,4}$)` (RegexOptions 512) → warning | `S0TSYWCLdISZ09nZljKf.RTAkReCLCY2AFHpyLFsA::.cctor` IL_000a/IL_0039, `sPMHZsCLAVO2yM1rWg5x.DyseO5CLyt8YpKPWFeT7::.cctor` |
| Artifacted body text | artifact text touching the band **0.15** × page height away from top and bottom → one warning per text object (details below) | `GZdjrnCLD6GEWKlLEskI.zNR9YACLbRgaavnk9MZl::OnPageStart` (`ldc.r8 0.15`) |
| Figure bounding box | figure whose content is on one page and has no Layout BBox → error `NoBoundingBox` | `VaNdAMdCH0mDS0JAbiEa.qBgMJIdCk8xfpZ0NrShs::EXndw2cCbHs`, single-page test `wdQijcNNPoBSJZ5d254L::Oo9NNrAd3wl` |
| Complete tables | Table without TH or TD → warning `PossibllyIncompleteTable` | `nEqtRTCLHtQgOpKYjLb0.UJoXj1CLkGX3ybK2x2nG::OnStructureElementStart` |
| Document language | syntax `^[a-zA-Z]{1,8}(-[a-zA-Z0-9]{1,8})*$` else error; primary `i` → warning; `x` → error; 2 letters must be ISO 639-1 (183 codes), 3 letters ISO 639-2 (482) or 639-3 (7,920), otherwise error `PrimarySubtagUnknown` | `rseBXIdjavMX3ZJaSGiE.uR9TvBdjUlwlwZoBcjTw::OnDocumentStart` 0x06003B97 and `.cctor`; lists in `vu3iieCXkPt5QavqfoK4`, `AHC2NYCX9KpLJfaUGEDr`, `VbQ7duCXYIPsSVb0cBbO` (→ `langcodes.rs`) |
| Bookmarks | any H/H1–H6 and no outline items → error `HeadingsMissingBookmarks` (no page threshold) | `Nsy4p6CoHfMAZSlsqBQX.WJ107ACokVBawrYYmeNA` |

## Text contrast (WCAG 1.4.3)

`CIUQSUCvV8SHH2AjCtZp.uPrSyUCvrXq2S6sAcIGS` (id `TextContentHasValidContrast`):

| Value | Where |
|---|---|
| page bitmap = page width × height in points (1 px/pt), rendered with `TextRenderSettings.RenderText = false` | `PgalWdd5oXwq7lTJgh20.daCipJd5LpO6dLQTJHVq::Kl7dwXmB1Gb` 0x06003E7B / `meHd5IN0TQ9` |
| large text: size ≥ **18** pt, or ≥ **14** pt when the font is bold | `DHPCvYm1aRW` 0x06003248 IL_002f/IL_003d |
| required ratio **3.0** for large text, **4.5** otherwise | IL_0058/IL_0066 |
| per glyph 9 samples at centre ± ¼ width/height, weights 1-2-1 / 2-3-2 / 1-2-1 (only in-bitmap samples count) | `rGKCvZAfctv` 0x0600324A |
| fail when (sum of weights of samples meeting the ratio) / (number of samples) < **0.45**; one report per text object; whitespace glyphs skipped (`String.IsNullOrWhiteSpace`) | `DHPCvYm1aRW` IL_0108–IL_0164 |

Rebuild difference: glyph boxes are approximated by splitting each text run evenly, and bold is
taken from the font name, FontWeight ≥ 700 or the ForceBold flag (the original's
`hiqdnuQfTlM` helper wasn't followed further). Rotated pages are skipped.

## Viewer and tools (from form resources, unchanged)

| Value | Source |
|---|---|
| Zoom list 10, 25, 50, 75, 100, 125, 150, 200, 400, 500 %, Fit Page, Fit Page Width | MainForm `barButtonItem17`–`28` |
| Tree menu: Insert (Before/After/Subordinated), Delete (Upmost tags / Tags and content), Enclose (tag order / selection order) | `A4.Quickfix.Properties.Resources` `TreeList1_ContextMenu_*` |
| Bookmarks per level H1–H6: Bold / Italic / Color / Open | `CreateBookmarksForm` |
| Destination kinds: Captions, Headings, Links, Lists, Notes, Pages, References, Tables | `CreateDestinationsForm` |

## Repair tools (MainForm click handlers → tool classes, entry `exMdVgTH6aj`)

Handlers were found by matching each ribbon button's designer name (decrypted strings in
`P1u40StsKIYsobx33iL.Hle1ZStXb6qiLOvEBM6`, the MainForm) to its `add_ItemClick` handler.

| Tool | Behaviour | Source |
|---|---|---|
| Remove All Containers | for every page, walks the content (deepest first) and detaches every container, keeping its children; the structure tree is untouched. Rebuild: unwraps every BMC/BDC…EMC; q/Q groups stay because removing them changes the drawing in an operator-level model | handler `llMUqAU4pQ` 0x060004EB → `GXjikjJaMXPoHcBhea1.A3JdeHJUtN7MvicWcrO::exMdVgTH6aj` 0x06000462, `nnZJKscLBP` 0x06000463 |
| Remove Artifacts | same walk; detaches only marked-content containers whose tag is `Artifact`, keeping the content | `p1dU6rtdWb` 0x0600050F → `vdq03DJpd534xQUPt9c.bfGCKFJu415jUUf5Fme::yqPJi7R7sv` 0x06000466 |
| Artifact non-tagged content | collects each run of consecutive untagged content objects and puts the run into one new `Artifact` container; enters non-marked containers and form XObjects | `VlgUVV9oCP` 0x06000506 → `xUGfKCEM3jZwc7Liewk.QCrlqvEPrRY76mgPaCI::eT5EdK2cB5` 0x06000428, `hdOENGDJ0Y` |
| Fix Placement | walks the structure tree; Figure, Formula, Form or Note whose parent is a *grouping* element and that has no Placement gets Placement = Block (value 1); doesn't descend into those four | `I5aU0CAoUd` 0x0600050C → `ByHfJSELIJ2O4NOPmVN.uvLxeFEsINfOAQupcdC::RXZEot2YFB` 0x06000452, `EEWEI295nm` 0x06000453; parent test `wdQijcNNPoBSJZ5d254L::ejDNNDJ5Ajg` (grouping set) |

## Settled from the original (formerly estimated)

| Value | Result | Source |
|---|---|---|
| Page scale at 100 % | **1 screen pixel per point** (times the display scaling), not 96/72 | 100 % sets the viewer zoom to `cyCT14gL1X6gM9q3Lbn::B3xdTtPLW37` = 1.0; the only other factor is `DeviceDpi / 96` (`WACx8rAgQtB948L119r::Ud96cMIgYO`); under Wine the original shows a 595 pt page 595 px wide at 100 % (`.original-run/shots/z100.png`) |
| Tag Selection rule | **every object whose bounds touch the box**, even partly | the box goes to `dZShA1B31XgCe76e8Bm::ryrlQNOjMI` → `GetSelectionByFrame(frame, mode 1, …)` → `PpHq7pMpfdUw9HCFdvZL::s17MidjR5Lr` (intersects; mode 0 = fully contained `KiQMiNOgSU8`, mode 2 = more than half covered `lXBMiCyZGHP`) |
| Table regularity | every row's width (ColSpan of its TH/TD, plus RowSpans from rows above) is compared with the **first** row's; each differing row is a warning; when none differs, a RowSpan reaching below the last row is one warning on the table | `jJDOMNdJKalrVmWoQYPm.VycwAmdJaGhrTf64lxKc::EXndw2cCbHs`, `unIdJpUQlTG`, rows from `GetRowStructureElements` (TR, and TR inside THead/TBody/TFoot) |
| Artifacted body text | **one warning per artifact text object** that has a letter and touches the band between the top and bottom 15 % of the page, unless it also touches the BBox of a Figure on that page | `GZdjrnCLD6GEWKlLEskI.zNR9YACLbRgaavnk9MZl::C76CLEGw6B4`, `OnStructureEnd`, role list `XwSCsVOyrsV` = Figure |
| Annotation alternative text | an element with Alt passes; Link, Movie, Screen, Watermark and 3D annotations whose Contents and element text are both empty or blank get the *"Contents" entry … only comprised of whitespace* warning; any other with neither gets *Alternative description missing*; Popup, Widget, PrinterMark, TrapNet and hidden ones are skipped | `h3D83tCz1HeWwRp2mFuD.udsqE1CzJAWNdjHODrbK::OnAnnotation`, type set `XIoCzjlSxlS` (enum values 1, 18, 20, 23, 24) |
| Counting | each annotation, font object, artifact text object and low-contrast text object is a finding of its own (the original's tree counts them separately) | checker trees of the 65 test files |
| Contrast and text rendering mode | filled text (Tr 0) is checked in its fill colour, outlined text (Tr 1, 2) in its stroke colour; invisible (Tr 3) and clipping (Tr 4-7) text isn't checked | `uPrSyUCvrXq2S6sAcIGS::OnText` IL_0054–IL_006f, IL_00cc–IL_012c; confirmed in the original with test file 065 |
| Undo | 30 steps, each tool one step | TagCraft's own (the original has no Undo) |

## Reset Zooms

| Tool | Behaviour | Source |
|---|---|---|
| Reset Zooms (Extras › Navigation) | for every Link annotation, the destination of its GoTo action's D, or else its Dest, explicit or named (Names › Dests): an XYZ destination gets zoom 0 (keep the reader's zoom). The original also writes index 4 of named destinations that aren't XYZ (the right edge of a FitR); TagCraft leaves those alone, because that would move the destination | handler `EIxUnjAvYP` → `AGBnJi1EDPriB7EL7if.rk9pUx1DW7AEaGtHSPl::ggg1JLDigU` |

## Ribbon layout

Read from the original's form setup (`Hle1ZStXb6qiLOvEBM6::NBOuIHpl8U`, every
`ItemLinks.Add` and `Groups.AddRange`):

| Ribbon | Groups and buttons, in order |
|---|---|
| File (application menu) | Open, Close, Save, Save as..., Product Information, License Information, Quit |
| Logical Structure | Tags & Roles: Rename Tags, Fix Roles, Apply Standard Tags, Delete Empty Tags · Properties: Add Note IDs, Fix Placement · Advanced: Remove broken MCRs, Repair Parent Keys, Remove Corrupt Elements, Rebuild Structural Parent Tree, Remove Logical Structure |
| Content | Content: Artifact non-tagged content, Remove Artifacts, Remove All Containers, Insert Spaces, Flatten FormXObjects |
| Font | Font: Fix CID to GID Mapping, Edit Unicode Mapping |
| Extras | Metadata: Add PDF/UA identifier, Remove Suspect Flag, Flag as tagged · Annotations: Set Contents key of Link annotations, Delete Non-Referenced Link Annotations · Navigation: Add Bookmarks, Set Tab Order, Create Destinations, Reset Zooms, Add Links to Table of Content · Accessibility Support Properties: Remove Language Assignments, Remove Alternate Descriptions, Remove Replacement Text, Remove Expansion Text |
| Viewer | Navigation: Previous, page number, Next · Zoom: Zoom Out, Zoom In, Zoom (10–500 %, Fit Page, Fit Page Width), Page Width · Tools: Tag Selection, Table |
| axesFlip | Apply Template (not shown when the original ran here; not rebuilt) |

TagCraft has the same tabs, groups and buttons in the same order, with its own pictures
(Phosphor icons, MIT) and two additions: File › Undo and Viewer › Tools › Show tags on page.

## Font tools, TOC links and Table tool

| Tool | Behaviour | Source |
|---|---|---|
| Fix CID to GID Mapping | walks every font; an embedded Type 2 CID font without a stream or `/Identity` CIDToGIDMap gets `/Identity` (PDF/UA-1 7.21.3.2) | handler `LQrUevIgwd` 0x0600050B → `bDWG32E3HhC1FikjuxA.tW0LPwEOE3O0aJjpKm8::exMdVgTH6aj`, `j2kEvQT3N9`, `LkfE4Zyboe` |
| Insert Spaces | options missing space width 25 %, base line displacement 50 %, truncation 70 %, extent 500 % (ranges 0–100, 0–100, 0–100, 0–1000) and "Force use of built-in space font"; only tagged text (marked content with an MCID); a space goes in when the base line moves more than the displacement limit, or the gap is wider than truncation % of a space and narrower than a space plus extent %; not after a hyphen or a space already there; a font without a space gets the space anyway (its width is the missing space width) | handler `hnGUylcLlE` 0x0600050D → dialog `NlJtW9tcEFFEppblXQ6.sfaOC4tYurZwmuCW6mV`, tool `kWy4blJPBSk0cDeJ3Z0.rQkkFIEz73t3sJYcaQP`, decisions 0x0600045F / 0x0600045A |
| Flatten FormXObjects | form XObjects painted on a page are drawn into the page content (q, Matrix cm, BBox clip, form content, Q) with their resources renamed onto the page; forms with MCIDs or a transparency group are kept (own safety choice) | handler `Of4UdQ7Qo2` 0x060004E9 → `Kh1DHWDCVPGvE5HxCXq.rOaOZ4DNF3kUcKaXRC2` |
| Edit Unicode Mapping | dialog per font: codes used, current Unicode, new text; writes a new ToUnicode CMap | handler `WgjU54Qtra` 0x06000502 → dialog `Tj7qoxSivbyYKZ5e5RI.RlCjjeSpJpQiTBWQTpe` |
| Add Links to Table of Content | collects every TOCI inside TOC elements, then a dialog pairs each with its target; the rebuild matches by text, makes TOCI › Link › (content + OBJR) and a Link annotation with `/Dest` to the heading | handler `nSxUSSoFHn` 0x060004FF → `WonCfIDSi0SObYUGUEv.nxgBuID8QuasKgQex1Y`, dialog `Jmlo9lm9MG90itZ3jac.vVglBimh2tI0aRFWbLc` |
| Table | grid of the selected table's cells: header/data cell and Scope; shortcuts for first row / first column | ribbon `barButtonItemTableTool` (Viewer › Tools; a page-view mode in the original) — the dialog's layout is the rebuild's own |

## Measured behaviour (mechanics-measured.json)

Craft Anything reads mechanics.json but, in its own words, "does not yet measure runtime
behavior against its values", so its check keeps saying *Mechanics behavior has not been
measured*. No change to the app can clear that line.

TagCraft therefore measures itself: `tagcraft --measure-mechanics` makes a small PDF for each
value (just below and just above a threshold, or with and without the condition), runs the
checker or tool on it and writes what happened to **mechanics-measured.json**. The tests
`every_measurable_value_matches_the_sheet` and `comparison_files_behave_as_the_original_did`
run the same measurements on every build.

Result: **37 values match, 0 differ, 3 not measured.** The 3 are internal steps of the
contrast check (sample coverage, sample grid, bitmap resolution); they have no output of their
own and are covered by the four contrast measurements, which the original confirms.

## Compared with the original, running under Wine (mechanics-vs-original.json)

The original runs on this computer under Wine 11.22 in a private Wine folder
(`app/.original-run/`) with Microsoft .NET Framework 4.8 (Wine's own .NET stand-in crashes in
the original's interface toolkit: `DevExpress.Utils.Helpers.ImageGuard` uses
`Reflection.Emit` on a field Mono's System.Drawing lacks). It starts in trial mode (watermarks
on save, no overwriting), which doesn't affect checking. A helper loaded into the original's own
process (`tools/original-host.cs`) opens a file, runs the checker, reads the whole checker tree
and the tag tree, runs a ribbon command, saves, and takes pictures of the window;
`tools/compare-original.sh` runs it on every test file.

**All 65 test PDFs give the same checker tree** (PDF/UA, WCAG and Quality: every branch, count
and message) in the original and in TagCraft (`tools/compare-results.py`), and **all 16 tool
results are the same** (`tools/compare-tools.py`: the file each program saved after the tool,
compared with `tagcraft --dump`; the original's trial watermark left out). The comparison found
and fixed these differences along the way: the structure-tree-missing message the original
doesn't give, the whitespace annotation warning, table header assignments, counting each font
object, link annotation and artifact text separately, table regularity against the first row,
and a block element in an inline parent being reported even with Placement Block.

An earlier set of test PDFs the original found defective (*"An item with the same key has
already been added"* when checking) was written without a structural parent tree; every test
PDF now gets one.

## Added in TagCraft: OCR Text in Images

The original has no OCR. TagCraft's **OCR Text in Images** (Content › Recognition) draws each
picture's area of the page at 300 dpi and reads it with Tesseract 5.5.4, which is compiled
into TagCraft (`build.rs` builds Leptonica 1.87.0 and Tesseract from `third_party/` as static
libraries; the C interface: Init5 with the language file in memory, LSTM engine, page
segmentation 3, 300 ppi, `TessBaseAPIGetTsvText`), and takes the words with their boxes from
the TSV. With *Tag the text* each paragraph is written as invisible text (Tr 3)
in Tesseract's GlyphLessFont (embedded Type 0 font, Identity-H, every code its own Unicode
value through ToUnicode, all codes drawn with the one blank glyph), each word placed and
stretched (Tz) over its box, inside a `/P <</MCID n>> BDC` section with a P tag where the
picture's tag was; the picture becomes an Artifact and an emptied tag is removed. With
*alternative text* the text becomes the Figure's Alt. Turned pages (/Rotate 90, 180, 270)
are drawn upright and the text is written in the page's turned coordinates (a `cm` from the
upright view to the page). A page with no picture TagCraft can single out and no text at all
is read as a whole. Pictures smaller than 20 pt and pictures with tagged text over them are
left out; pictures with an untagged text layer (a scanner's OCR) are read only with *Read
again*, which makes that old text an artifact. English (tessdata_fast) is
built into the program; other language files are found in `~/.local/share/tagcraft/tessdata`,
`$TESSDATA_PREFIX` and the system's tessdata folders, and missing ones are downloaded from
tesseract-ocr/tessdata_fast. Tests: `src/ocr_tests.rs`
(a picture of two lines of text becomes word-correct P tags over the picture, the checker
reports no font or contrast problems; a turned page, a picture painted through a pattern and
a wrong scanner text layer are each read correctly).

## Added in TagCraft: Tag Text Automatically

For PDFs with real but untagged text (`src/autotag.rs`). Untagged, non-artifact text objects
are grouped into lines (vertical overlap of at least half the smaller height), lines in
reading order top to bottom, pieces left to right. The body size is the size with the most
pieces; a line at least 1.2 × body is a heading (largest size H1, next H2, the rest H3), unless
it is a form field (underscores, a trailing colon or blank filler) or longer than 120
characters. Neighbouring P lines join one paragraph when the gap is under 0.8 × the line height
and the size is the same; field lines stay apart. Each run of pieces drawn one after another
on a line (with the q, cm and Q around each text object, as macOS writes every word) is one
marked-content sequence, so words written in pieces stay whole; blank runs wider than 1.5 ×
the text size become artifacts. Tested on a Word-made, macOS-written waiver form: title H1,
heading H2, four paragraphs, the form's field lines one paragraph each.

## Not in this version

- **AI check**: the original sends page images to a 75 MB YOLO model it ships; not rebuilt.
- **axesFlip template** (`barButtonItemAxesFlipApplyTemplate`): hands the document to the
  separate axesFlip product.
- Licensing / sign-in.

See docs/FEATURES.md for the full list of the original's commands and where each one is.
