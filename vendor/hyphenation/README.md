# Hyphenation patterns

The TeX hyphenation patterns (hyph-utf8, https://www.hyphenation.org and
https://github.com/hyphenation/tex-hyphen) of 35 languages, unchanged, as Tectonic's bundle has them.
`wordcraft-layout`'s `src/para/hyphens.rs` builds them into the program. Each file's authors and licence
stand at its head and in `../wordcraft-licenses/hyphenation-LICENSES.txt`; Hungarian is used under the
MPL 1.1. Languages whose patterns are under the GPL or LGPL, or name no licence (Czech, Slovak,
Indonesian, Irish, Macedonian, Latvian, Armenian, Romanian, Esperanto), follow TagCraft's own syllable
rules in `hyphens.rs` instead.
