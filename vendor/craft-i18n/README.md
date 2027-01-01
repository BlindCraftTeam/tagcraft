# Hyphenation lists

Six files of WordCraft's craft-i18n (https://github.com/storytold/craft-i18n, revision
`c239f934ace90b7939afaceb23b472ceeafd6b8a`), unchanged: the English word list and patterns, and the
German, Italian, Polish and Portuguese patterns. `.cargo/config.toml` names this folder to
craft-proof's build script (`CRAFT_I18N_DIR`), which builds them into the program; the script also
looks for spelling lists, which TagCraft doesn't need. Authors and licences:
`../wordcraft-licenses/hyphenation-LICENSES.txt`.
