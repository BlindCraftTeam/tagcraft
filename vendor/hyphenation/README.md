# Hyphenation patterns

The TeX hyphenation patterns (hyph-utf8, https://www.hyphenation.org and
https://github.com/hyphenation/tex-hyphen) of 41 languages, unchanged: 35 as Tectonic's bundle has them, and Slovak, Irish, Albanian,
Kazakh and Esperanto from the project itself (2027-01-01), and Latvian (2027-01-02).
`wordcraft-layout`'s `src/para/hyphens.rs` builds them into the program. Each file's authors and licence
stand at its head and in `../wordcraft-licenses/hyphenation-LICENSES.txt`; Hungarian is used under the
MPL 1.1, Irish under the MIT licence and Latvian under the LGPL 2.1, whose text is in
`../wordcraft-licenses/hyphenation-Latvian-LGPL-2.1.txt`.

Six languages have other sources, as their files there name no licence, or one TagCraft does not use:

- Czech: `csskhyphen.pat`, the Czechoslovak patterns of Petr and Ondřej Sojka (MIT licence, version
  2021-07-21, https://github.com/ondrejsojka/cshyphen), unchanged. The file holds only the patterns.
- Armenian, Indonesian, Macedonian, Malay and Romanian: made for TagCraft from the hyphenated words of
  the English Wiktionary (CC BY-SA 4.0, as https://kaikki.org gave them on 2027-01-02) with a program
  that works as TeX's patgen does, in the form of the TeX files. Each was tried first on words it had
  not been made from. The files are under CC BY-SA 4.0 like the words.
