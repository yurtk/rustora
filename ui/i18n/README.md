# Translating RustOra

RustOra's interface is written in English. Its translations are standard gettext PO files, one per language:

| File | Language |
|---|---|
| `uk.po` | Ukrainian |
| `de.po` | German |
| `fr.po` | French |
| `it.po` | Italian |
| `es.po` | Spanish |
| `rustora.pot` | the template: every text, untranslated (to start a new language) |

The files are compiled into the program, so a change shows after the next build.

## Editing a translation

Open the `.po` file in a PO editor such as [Poedit](https://poedit.net/) (free), or in any text editor. Each entry
looks like this:

```po
#. button: deletes a scheduler job (DBMS_SCHEDULER.DROP_JOB)
#: ui/src/job_view.rs
msgid "Drop"
msgstr "Видалити"
```

- `msgid` is the English text, exactly as in the code. Do not change it.
- `msgstr` is the translation. Empty means "not translated yet": the program shows the English text.
- `#.` lines are notes about where or how a text is used. `#:` lines name the source files that show it.
- `#, fuzzy` marks a translation to check; the program ignores it until the mark is removed.
- Lines starting with `# ` are your own comments; they are kept when the files are updated.

### Rules

- **Values.** `{}` is a value the program puts in, such as a number or a name. Keep as many as the English has. To
  put them in another order, number them from 0 in the English order: English `"Row {} of {}"` can become
  `"{1} rows, now row {0}"`.
- **Spaces and punctuation** at the start or end matter: `" · new"` is added after another text.
- **Do not translate** SQL and Oracle words (SELECT, ROWID, DBMS_SCHEDULER, NLS_LANG, PL/SQL, BLOB, CLOB), file
  formats (CSV, UTF-8, Windows-1251) or the program's name.
- **Keys** may use your language's names where people know them (German `Strg` for Ctrl), or stay as they are.
- **Quotation marks**: use your language's own ones (« », „ “).
- **Plurals**: texts like `"{} row(s)"` have one form for all numbers; write the most natural single form.
- Keep texts about as long as the English where you can: buttons and column headers have little room.

### Checking

From the repository's root:

```bash
cargo test -p ui every_text_is_translated
```

It lists every text that is missing, untranslated, still fuzzy, or has a different number of values than the English.

## When the code's texts change (for developers)

Texts are marked in the code with `tr("…")` or `trf!("… {} …", value)`. Texts given to `tr` from a variable (lists of
options, labels from the `common` crate) are listed in `DYNAMIC` in `ui/src/i18n.rs`, and notes for translators in
`NOTES` beside it. After adding, changing or removing texts, update the files:

```bash
cargo test -p ui update_translation_files -- --ignored
```

It adds new texts to every `.po` file (untranslated), removes texts no longer in the code, refreshes the source file
references and notes, and rewrites `rustora.pot`. Translations and translators' comments are kept. Until the new
texts are translated, `every_text_is_translated` fails and lists them.

## Adding a language

1. Copy `rustora.pot` to `<code>.po` (the ISO 639-1 code: `pl.po` for Polish) and set `Language: <code>` in its
   header.
2. In `ui/src/i18n.rs`, add the language to `Lang` (its variant, `ALL`, `code`, its own name in `name`, the file in
   `po_file`) and its English name in `english_name` in the tests.
3. Run the update command above, then translate.

The interface's fonts cover the Latin, Cyrillic and Greek alphabets; other scripts need a font added to the program.
