# OCR engine sources

TagCraft builds its OCR engine from these unmodified upstream releases (`build.rs`), as
static libraries linked into the program, so OCR needs nothing installed.

| Folder | Release | Downloaded from | SHA-256 of the release archive | Licence |
|---|---|---|---|---|
| `tesseract-5.5.4` | Tesseract OCR 5.5.4 | https://github.com/tesseract-ocr/tesseract/archive/refs/tags/5.5.4.tar.gz | `a8dbf8b8c8ee427ff6ad1d99116502feaf59440af1adb893caf60a6576826cf4` | Apache-2.0 (`tesseract-5.5.4/LICENSE`) |
| `leptonica-1.87.0` | Leptonica 1.87.0 | https://github.com/DanBloomberg/leptonica/archive/refs/tags/1.87.0.tar.gz | `fa2b40c5caea96d1bb93a97486262aed8731b69ce25a84a6bf5d25323e33f631` | BSD 2-clause (`leptonica-1.87.0/leptonica-license.txt`) |

Leptonica's `prog/` folder (test programs and their test images, not built) was left out to
save space; nothing else was changed.

The English language file `assets/tessdata/eng.traineddata` is from
https://github.com/tesseract-ocr/tessdata_fast (Apache-2.0), SHA-256
`7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2`.

Build settings (see `build.rs`): Release, static, position-independent, CMake policy minimum
3.5 (needed by CMake 4); no image-file formats, OpenMP, curl, libarchive, training tools or
graphics. Building needs CMake and a C++17 compiler; the first build takes a few minutes and
is kept in `target/`.
