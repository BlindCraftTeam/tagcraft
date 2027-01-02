# Hyphenation patterns

The TeX hyphenation patterns (hyph-utf8, https://www.hyphenation.org and
https://github.com/hyphenation/tex-hyphen) of 40 languages, unchanged: 35 as Tectonic's bundle has them, and Slovak, Irish, Albanian,
Kazakh and Esperanto from the project itself (2027-01-01).
`wordcraft-layout`'s `src/para/hyphens.rs` builds them into the program. Each file's authors and licence
stand at its head and in `../wordcraft-licenses/hyphenation-LICENSES.txt`; Hungarian is used under the
MPL 1.1 and Irish under the MIT licence. Languages whose patterns are under the GPL or LGPL, or name no licence (Czech,
Indonesian, Macedonian, Latvian, Armenian, Romanian), follow TagCraft's own syllable
rules in `hyphens.rs` instead.
