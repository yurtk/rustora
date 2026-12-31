# RustOra user guide

> [!WARNING]
> RustOra is provided "as is", without warranty of any kind. It can change and delete data in your database, and you use
> it at your own risk: the authors are not liable for any damage or loss of data. Keep backups, and choose
> [Manual commit](#transactions) to be able to roll changes back: by default every change is committed at once.

- [Connecting](#connecting)
- [Sessions](#sessions)
- [Object browser](#object-browser)
- [SQL editor](#sql-editor)
- [Query results](#query-results)
- [Editing data](#editing-data)
- [Transactions](#transactions)
- [Table editor](#table-editor)
- [Search in source](#search-in-source)
- [PL/SQL debugger](#plsql-debugger)
- [Scheduler jobs](#scheduler-jobs)
- [Tabs and closing](#tabs-and-closing)
- [Settings](#settings)
- [Running on Linux and Windows](#running-on-linux-and-windows)
- [Building from source](#building-from-source)
- [Web version](#web-version)
- [Making a release](#making-a-release)

## Connecting

Connect with user, password and a connect string such as `host:1521/SERVICE`, as Normal, SYSDBA or SYSOPER.

"Save password" (desktop only) keeps the password in the system credential store (Secret Service on Linux, Windows
Credential Manager on Windows), never in the settings file.

**Log out** (top of the object browser, next to `USER@connect string`) closes the connection; the login form comes
back. The tabs stay open and are kept for that login: logging in again as the same user goes on with them, and
logging in as another user puts them away and opens that user's. With an open transaction it asks first whether to
commit or roll back. Without "Save password", the password field is cleared.

## Sessions

The open tabs are remembered per login (user and connect string) and opened again on that login's next connect:

- SQL editors with their text (typed but unsaved text stays marked);
- table and view tabs with their section, Data filter and sorting;
- table structure editors (reloaded from the database);
- Search in source.

Results, unsaved grid changes and debug tabs are not kept. The SQL text is stored in the settings file (the browser's
local storage on the web).

## Object browser

Pick an object type, then double-click an object (the filter above the list finds names in any case). Names are listed
by character code: digits before letters (`SQ_185_TTN` before `SQ_PROV`). The list is read again when you pick a type,
after a statement or script from the SQL editor changes the database, and after RustOra's own changes (table editor,
Drop…, New view…); the **⟳** button at the right of the type reads it again for changes made elsewhere (another tool
or session).

**Invalid objects** are shown in red with a ⚠ after the name; hover one for what it means. An object is invalid when it
did not compile, or when something it uses has changed since it was compiled: Oracle then compiles it again when it is
next used, so it may well work. A materialized view is marked in orange instead: it becomes invalid whenever its tables'
rows change, which is no error, and its data can still be read. The marks are as of the last time the list was read.
**Recompile** in an invalid object's right-click menu compiles it again (`ALTER … COMPILE`; PL/SQL keeps the settings it
was compiled with, a package or type is compiled with its body). The status bar tells whether it is valid now; if it
still has errors, a PL/SQL object's source opens with them marked. Like all DDL it commits an open transaction, so it
asks first when there is one. Oracle waits while another session uses the object: **Stop** above the list gives up.

- **Tables and views** open a tab with **Columns**, **Data**, **Triggers**, **Details** and **SQL** sections (a view shows **SQL** second, after Columns). A view's data is read-only; its SQL
  can be edited in the SQL editor (line numbers, completion, find / replace, formatter): **Apply** or F5 runs it to
  replace the view, **Revert** discards the edits. Before replacing the view, Apply checks the edited SQL: it creates
  the view under a temporary name without FORCE, then drops it. If the query has an error (a missing table or
  column, a syntax error), Oracle refuses that temporary view, the error is shown, and the view stays as it was,
  instead of being replaced by an invalid one. Once the view is replaced, its Columns, Data and Details are read again
  when you next open them.
  **Edit comments…** (in a view's Columns section) changes the comment of the view and those of its columns; the
  dialog's DDL tab shows the statements OK runs (COMMENT ON TABLE, which is for views too, and COMMENT ON COLUMN). An
  empty field removes the comment. The SQL section shows the comments as well, as COMMENT ON statements after the view:
  there you can change, add or take out lines, and Apply sets the comments once it has replaced the view. A new view's
  SQL can have them too.
  **New view…** (a button, and in a view's right-click menu, with the VIEW type chosen) opens a tab with only the SQL
  section, holding a CREATE OR REPLACE VIEW to complete; **Create** or F5 checks it the same way and creates the
  view, and the tab then becomes the view's tab with all its sections.
  **Triggers** lists the triggers on the table or view: type, event, status, whether it is valid, and its WHEN
  condition, with the selected trigger's DDL below. **Disable** / **Enable** switches the selected trigger off or on
  (ALTER TRIGGER); **Open** (or a double-click) opens it in an editor tab, where F5 compiles it.
  **Details** shows what the dictionary has on it: when it was created and last changed, its status and comment; for
  a table also the number of rows, blocks, average row length and when statistics were last gathered (these come
  from the statistics, so they are empty or out of date until DBMS_STATS has run), the size of its segments,
  tablespace, partitioning, compression, logging and the like; for a view whether it is read-only or has a check
  option.
- **Materialized views** (MATERIALIZED VIEW) open a tab with **Columns**, **Data**, **Details** and **SQL**, all
  read-only. Details shows how and when it is refreshed (refresh mode and method, build mode, whether it can be
  refreshed fast, the last refresh and its type, staleness, compile state, updatable, query rewrite), followed by
  what its table has: rows, statistics, size and so on. **Edit…** opens a dialog to change how it is refreshed: the
  refresh method (Complete, Fast, Force, Never), the mode (on demand or on commit), the first and next refresh (date
  expressions such as `SYSDATE + 1/24`; empty leaves them as they are), query rewrite, and its comment; its last refresh
  and staleness are shown too. Its DDL tab shows the statements OK runs (ALTER MATERIALIZED VIEW, COMMENT ON
  MATERIALIZED VIEW). The query and the name cannot be changed this way: that takes dropping and creating it again.
- **Sequences** open a tab with **Details** (created and last changed, status, minimum and maximum value,
  increment, cycle, order, cache size and last number: the next value to be written to disk, which is past the
  values the cache hands out) and **SQL** (its DDL, read-only). **Edit…** opens a dialog with its name and settings
  (start with, increment, minimum and maximum, cache, cycle, order), and on its DDL tab the statements OK runs: ALTER
  SEQUENCE for the changed settings, RESTART START WITH for a new start value (Oracle 18c on), and RENAME for a new
  name. An empty minimum or maximum is NOMINVALUE / NOMAXVALUE.
- **Synonyms** open a tab with **Details** (what the synonym stands for: owner and object, a database link, and the
  object's type and status, a dash when it is not there or not visible to you) and **SQL** (its DDL). **Open target**
  opens the object it stands for, as "Open declaration" does: your own tables and views in their tab, others' and
  other objects as their DDL.
- **Database links** open a tab with **Details** (its user and host, when it was created) and **SQL** (its DDL; Oracle
  does not show the password). **Test** runs `SELECT 1 FROM dual` over the link and says in the status line whether it
  works. A query over a link starts a transaction, so Commit / Rollback may show up afterwards.
- **Java**: a **JAVA SOURCE** opens its source, which F5 compiles (CREATE AND COMPILE JAVA SOURCE), like PL/SQL; a
  **JAVA CLASS** or **JAVA RESOURCE** opens a tab with **Details** (for a class: kind, accessibility, abstract, final,
  inner, debug, its source, superclass and outer class, from USER_JAVA_CLASSES) and **SQL** (what DBMS_METADATA gives).
  Java names (`com/acme/Util`) are shown as they are.
- **Scheduler jobs** (JOB) open a tab with **Details**, **Run log** and **SQL** sections; see
  [Scheduler jobs](#scheduler-jobs). Programs (PROGRAM) and schedules (SCHEDULE) open the DBMS_SCHEDULER calls that
  create them.
- **Other objects** open their DDL or source (via DBMS_METADATA). Edit it and press F5 to compile; compile errors are
  marked in the editor (see [Compile errors](#sql-editor)).

**Database objects.** The dim **🗄** button next to **⟳** switches the list to the database's objects, which belong
to no schema of yours; click it again to go back. Each opens a tab with **Details** and **SQL**:

- **PUBLIC SYNONYM**: its target (with **Open target**), and its CREATE PUBLIC SYNONYM.
- **PUBLIC DATABASE LINK**: its user and host, with **Test**.
- **RECYCLE BIN**: your dropped objects, the last dropped first, listed as `EMP · TABLE · BIN$…`. Details give the
  original name, type, tablespace, when it was dropped, and whether it can be restored or purged. **Restore**
  (FLASHBACK TABLE … TO BEFORE DROP) brings a table back under its original name, with its indexes, triggers and
  constraints; it fails when another table has that name now (the SQL section then gives the statement with RENAME
  TO, to run in an editor). **Purge…** removes a table or index for good, after asking. Both close the tab and read
  the list again; like all DDL, they commit an open transaction (Restore asks first then).
- **TABLESPACE**: status, contents, block size, extent and segment space management; your quota and usage, and
  whether it is your default; with access to DBA_DATA_FILES and DBA_FREE_SPACE also its files, size, used and free
  space.
- **USER**: its ID and when it was created, and the number of its objects you can see; its account (status, lock
  and expiry dates, default and temporary tablespaces, profile) for yourself, and for any user with access to
  DBA_USERS.

The SQL of a tablespace or user comes from DBMS_METADATA, which needs the SELECT_CATALOG_ROLE for them (except your
own user).

Right-click a table for **Edit table…** / **New table…** (see [Table editor](#table-editor)), a table or view for
**Drop…**, and a program unit for **Debug…** (see [PL/SQL debugger](#plsql-debugger)). **Drop…** asks first and shows
the statement on its SQL tab: **Cascade constraints** also drops the foreign keys of other tables that refer to it, and
for a table **Purge** drops it at once instead of into the recycle bin (from where FLASHBACK TABLE can restore it; a
dropped view cannot be restored). Like all DDL, it commits an open transaction.

## SQL editor

In a SQL tab, **Run** (F5, or Ctrl+Enter) runs the statement: a SELECT shows a grid; DDL, DML and PL/SQL are
executed. When the editor holds several statements, it runs the one at the cursor (or the last one before it).
The results panel below the editor has its own height in each tab: drag the line between them, and the other tabs
keep theirs. The source of a database object (a procedure, function, package or trigger, or DDL opened from the
object browser) has no results panel, only a status line for the compile result.

The editor colours keywords, strings, numbers, comments and Oracle's built-in functions, and the columns' aliases in a
SELECT list: the name after `AS`, or right after the column (`count(*) cnt`, `e.sal "Salary"`).

**Compile errors.** When a procedure, function, package, trigger or type compiles with errors (from ALL_ERRORS), each is
marked in the editor: a wavy line under the word at its place, its line tinted and its line number on red (orange for a
warning). Hover the line for the message. The errors are also listed below the editor (`Line 12, column 5: PLS-00201:
…`); a click goes to that place. The marks stay until the next compile; a script marks the errors of all its units.
A trigger's errors are placed from its DECLARE or BEGIN, which is where Oracle counts their lines from.

**Scripts.** **Run script** (Shift+F5) runs all the statements, one after another, and shows a log below, a line per
statement (its line number, its start, the result and the time); it stops at the first error, shown in red. A unit that
compiles with errors is shown in red too, but the script goes on, as in SQL*Plus. A SQL
statement ends at its `;`; a PL/SQL block or unit (DECLARE, BEGIN, CREATE PROCEDURE / FUNCTION / PACKAGE / TRIGGER /
TYPE) ends at a `/` alone on a line, as in SQL*Plus. Comments between statements are skipped. A query in a script only
reports how many rows it returns. Stop interrupts the running statement and ends the script. A database object's
source (opened from the object browser) is compiled whole, not split.

**DBMS_OUTPUT.** What a statement prints with `DBMS_OUTPUT.PUT_LINE` is shown below the editor once it has finished,
also when it failed after printing: in a script's log under the statement's line, for a single statement (Run) on its own,
and under the rows of a query whose functions print. Right-click the output and choose **Copy output** to copy all of it.
Nothing has to be switched on: a `SET SERVEROUTPUT ON` line, as scripts for SQL*Plus have, is skipped (other
SQL*Plus commands are not supported). Oracle hands the lines over only when the statement ends, so a
long-running block shows nothing until then. At most 100,000 lines (or about 5 MB) are shown per statement.

**Bind variables.** A statement with bind variables (`:p_id`, `:1`) first asks for their values, and the type each
is passed as. **Text** (the default) is converted by Oracle where it is compared with a number or a date (a date in
the session's date format). **Number** and **Date** are passed as a NUMBER and a DATE, typed in the regional formats
of **Settings** (the field shows an example; the database's form, `2026-11-30 14:05:00` or `1234.5`, works too):
choose them for values used in calculations or functions, such as `TRUNC(:d)` or `:d + 1`, where text gives
ORA-01722 "invalid number". A Date's value that is not a date (`SYSDATE`, `TRUNC(SYSDATE) - 1`) is taken as an
expression. **Expression** puts SQL into the statement in place of the variable, in brackets
(`SYSDATE - 7`, `TRUNC(SYSDATE, 'MM')`, a subquery): it is not bound but becomes part of the statement, so it is
checked and run with it. An empty value, or the NULL box, binds NULL. Values and types are remembered by name,
also after logging out, quitting or a crash (they are saved with RustOra's settings as soon as you click Run, as plain
text): the next run offers them again, and sorting or filtering the result reuses them. `:NEW` and `:OLD` in a
trigger being created are not bind variables and are not asked for.

**Completion.** After two letters of a table name (after FROM, JOIN, INTO, UPDATE, USING or a comma in the FROM list)
the editor offers your tables and views. Column names are offered for the tables of the statement, after `alias.` or
while typing in a column position. Oracle's built-in SQL functions (`NVL`, `TO_CHAR`, `TRUNC`, `LISTAGG`, `ROW_NUMBER`…)
follow the columns, with their arguments shown in the list: picking one writes `nvl()` with the cursor between the
brackets (functions without arguments, such as `SYSDATE`, are written without them). Functions come up by themselves
from the second letter, but not for a finished keyword such as `OR` or `FROM`. Ctrl+Space opens the list at any time
(with all the functions); Up / Down, Enter / Tab to pick, Esc to close.

**Open declaration.** Right-click a name in the editor (`EMP`, `HR.EMP`, `PKG.PROC`, a synonym, a cursor or variable)
and choose "Open declaration". A name declared in the text itself (a cursor, variable, constant, exception, parameter,
loop record, type, or a procedure or function of the package) is selected where it is declared: the declaration in
scope, so a procedure's own variable before a package-level one with the same name, and the specification's globals
from the body; `r.sal` goes to `r`. **Back** (Alt+Left, the "◀ Back" button above the editor, or the right-click menu)
returns to where you were, also from a tab that "Open declaration" or the outline went to; it goes back step by step.
Other names are looked up in the database: your own tables and views open in their Columns / Data / Triggers / Details / SQL tab, as from
the object browser; other objects open their DDL (a package's or type's specification) in a new tab, and for a package
member it jumps to the member. Names are resolved by Oracle (DBMS_UTILITY.NAME_RESOLVE); objects of other users open as plain SQL tabs.

**Outline.** For PL/SQL (packages, package and type bodies, procedures, functions, or code typed in a SQL tab) the
**Outline** button shows a panel with its procedures (▶), functions (ƒ) and cursors (≡), grouped by specification
and body, those declared inside a procedure indented under it. It opens by itself for a database object with several members. Click a
member to go to it; the member the cursor is in is highlighted. **⇄** (or Ctrl+Shift+B in the editor) goes from a
member's declaration in the specification to its body and back, overloads matched by their order. Ctrl+Shift+O puts
the cursor in the outline's filter: type part of a name and press Enter to go to the first match.

**Selecting long text.** Drag the selection past the editor's edge and the text scrolls on, faster the further the
pointer is from it; the mouse wheel works during the drag too.

**Cursor position.** The status bar at the bottom shows the cursor's line and column, counted in characters from 1.
Up, Down, PageUp and PageDown keep the cursor in its column, on shorter and empty lines too. Past the end of a line, Left
and Backspace move back towards the end and Right further away; typing or pasting there fills the gap with spaces.

**Brackets.** When the cursor is next to a bracket, it and its partner are boxed; a bracket without a partner is
boxed in red. Brackets in strings and comments are left out.

**Blocks.** A thin line runs down the left side of the PL/SQL block the cursor is in, from its first line to its END. With
the cursor at a keyword of the block (IF, ELSIF, ELSE, END IF; FOR, LOOP, END LOOP; CASE; BEGIN, EXCEPTION, END;
PROCEDURE, …), all of them are boxed. Alt+Up goes to the beginning of the block and Alt+Down to its END; pressed again,
they go to those of the block around it. Both are in the right-click menu too. Blocks are found by their keywords, so
badly indented code works as well.

**Indentation.** With several lines selected, or a whole one, Tab indents them by two spaces and Shift+Tab moves them
back; they stay selected, so the key can be pressed again. Lines indented with tabs get a tab. Without a selection,
Shift+Tab moves the cursor's line back, and Tab writes a tab.

**Comments.** Toggle comment in the editor's right-click menu (Ctrl+/) puts `-- ` before the selected lines, or the
cursor's line, lined up at their least indentation; blank lines are left alone. When all of them are commented out
already, it takes the `--` (and a space after it) away. The lines stay selected, so it can be used again.

**Find and replace.** Ctrl+F opens find, Ctrl+H find and replace. Matches are highlighted; Enter / F3 goes to the next,
Shift+Enter / Shift+F3 to the previous, "Aa" matches case, the underlined "ab" finds whole words
only (`id`, but not `emp_id`; Replace all then leaves the longer names alone too), Esc closes the bar.

**Files.** Open… (Ctrl+O) is after the tabs, next to `+`, whatever tab is open, and opens the file in a new tab.
Save (Ctrl+S) and Save as… (Ctrl+Shift+S) are above the editor; `*` on a tab marks unsaved
text. Open… starts in the folder the last file was opened from, Save as… in the folder the last file was saved to
(before the first one, where Open… starts), also after a restart. Files are UTF-8 (other encodings are refused rather than corrupted) and keep their line ends. In the web build,
Open uses the browser's file picker and Save downloads the file.

**Files changed by other programs.** On the desktop, RustOra looks at the files of the open tabs every two seconds.
When another program has written different text to one, a bar above the editor says so: **Reload** shows the file as it
is now (Ctrl+Z brings the editor's text back), **Keep mine** keeps the editor's text, marked unsaved, for Save to write
over the file. When the file now holds what the editor has, the tab simply counts as saved. A file that has been
deleted, moved or renamed is reported once; Save writes it again.

**Comparing a file with the database.** When a file holds the source of an object your schema has (a procedure, function,
package, trigger, type or view), **Compare** appears above the editor. It opens a tab with two panels that scroll
together: the source in the database at the left, the editor's text (with edits not saved yet) at the right, whole, with
the differences marked as in a diff file. A file with several objects, such as a package and its body, is compared
object by object; one the database does not have is shown as new.

- **Previous change** / **Next change** go through the differences; **Show in editor** goes to the text at the current one.
- **Compare again** reads the database's source again and takes the editor's text as it is now.
- Spaces at the ends of lines do not count. Oracle does not keep the CREATE line as it was written, so that line is
  compared by what it says: OR REPLACE, EDITIONABLE, the owner, quotes and the name's case make no difference.

**Diff files.** Open… also takes `.diff` and `.patch` files in the unified format (`diff -u`, `git diff`), and shows them
in two panels, **Before** and **After**, that scroll together: removed lines in red, added ones in green, and the part
of an edited line that differs marked darker. **Previous change** / **Next change** go through the changes. Only the
lines the file has are shown, with the numbers they have in the whole text. The tab is read-only;
**Open as text** opens the file itself in an editor. A file in another format opens as text.

**A diff of a database object.** When you are connected and the diff changes the source of a procedure, function,
package, trigger, type or view your schema has, its tab shows that object whole: **In the database** at the left, **With
the diff's changes** at the right, made in the source the database has now. The object is the one a `CREATE` line in the
diff, or the file's name in its header, tells (`HR.CALC_BONUS.prc`; for a `.sql` file, the only object with that name).
**Whole object** / **Diff** switch between this and the diff's own lines. When the changes do not fit the database's
source, or it has them already, ⚠ next to the switch says so; the diff's own lines are still shown. A diff opened before
connecting shows its objects once you connect.

**Applying a diff.** **Apply to database…** in a diff's tab makes its changes in the source the database has now, for
procedures, functions, packages, triggers, types and views of your schema. The dialog shows the object it found in the
diff or its file name (choose another if needed); **Check** reads the source and tells whether the changes fit:

- A change is made only where the lines around it are the same, also when they have moved to other lines. What others
  changed elsewhere is kept. If a part does not fit, or fits in several places, nothing is changed, and the dialog shows
  the first line that differs.
- Changes the database has already are recognized and not made twice.
- **Open in editor** opens the result in the object's tab, at the first change. The database is not changed until you
  compile it there (F5). Before that, the source as it was is saved to a file (`NAME.before.trg`): compiling commits at
  once, and running that file as a script (Shift+F5) puts the old source back.

Tables are changed with ALTER TABLE, not this way. A trigger's source ends with `ALTER TRIGGER … ENABLE` or `DISABLE`:
compiling runs it after CREATE TRIGGER, so a disabled trigger stays disabled.

## Query results

**Paging.** A query returns its first "Page size" rows (500 by default, set at the right of the result bar or as "Rows to fetch" in **Settings**). "Fetch
next" reads the next page from the still-open cursor and "Fetch all" reads the rest, up to 100,000 rows in the grid.

**Timing and Stop.** While a statement runs, the status line counts the time in bold next to a spinner (in minutes and
seconds after the first minute, in orange after 10 seconds), its tab has a spinner too, seen from the other tabs, and a
**Stop** button interrupts it (Oracle's break: the statement fails with ORA-01013 and the session stays usable; earlier uncommitted work in a
manual-commit transaction is kept). The same applies to a fetch, a view's Apply and the table editor's Apply. When the
statement ends, the status line shows how long it took (as seen by the app, including the network round trip).

**Sorting and filtering.** Right-click a column name for its menu:

- Sort ascending / descending: the database sorts all the rows (the query is wrapped as
  `SELECT * FROM (query) ORDER BY n`); ↑ / ↓ marks the column. Remove sorting.
- Filter by the value of the column's selected cell (`=` or `<>`, `IS NULL` / `IS NOT NULL` for NULL); Filter by this
  column… puts its name into the filter bar, to type the condition after it; Remove filter. Filters are added with AND.

The **Filter** bar above a result (and a table's Data section) reruns the query with a WHERE condition on its columns.
Typing the start of a column name there lists the matching columns under the cursor: Up / Down choose, Enter or Tab
inserts one, Esc closes the list.
A new query starts unsorted and unfiltered. A table's filter and sorting are kept with the session; if Oracle refuses them
when the tab is opened again, they are removed and all rows are shown, with the reason in the status line.

**Selecting and copying.** Select cells by clicking, dragging or Shift+clicking, or a whole column by its name
(Ctrl+A all, Esc none). From the keyboard:

| Keys | Action |
|---|---|
| Arrows | move the cell cursor (Shift extends the selection) |
| Home / End | first / last column of the row |
| Ctrl+Home / Ctrl+End | first / last cell |
| PageUp / PageDown | one screenful up / down |
| Enter or F2 | edit the cell |
| Ctrl+C | copy as tab-separated text, in the [regional formats](#settings) (pastes as a block into spreadsheets) |

The right-click menu also copies the cells with column names or as CSV, and copies a row or the whole result as CSV.

**Record view.** **Record** (or Tab) shows the result one row at a time, as a list of its columns and values. Up / Down
go through the columns; Left / Right, PageUp / PageDown and the « ‹ › » buttons go to the first / previous / next /
last row. Values are selected, edited and copied as in the grid, and Tab goes back to the grid at the same cell.

**BLOB values.** A BLOB cell shows the value's size (`BLOB · 71.2 KB`); the content is read only when you look at it.
Double-click the cell (or right-click: **View BLOB…**) to open it in a window:

- The window recognises images (PNG, JPEG, GIF, BMP, WebP), PDF, ZIP (including .docx and .xlsx), gzip, XML, JSON and
  text, and opens in the fitting view: **Image**, **Text** or **Hex** (offset, bytes and characters). You can switch
  between them.
- The Text view's **Encoding** reads UTF-8, UTF-16 (LE / BE) and the European code pages: Windows-1250 to 1254 and
  1257, ISO-8859-2, -4, -5, -7, -13, -15 and -16, KOI8-U, KOI8-R, IBM866 and Mac Roman. It starts with UTF-16 when the
  value begins with a byte order mark, UTF-8 when it is valid UTF-8, and otherwise with the default encoding:
  **Make default** beside the list, or **BLOB text encoding** in [Settings](#settings), sets it. Without one
  (Automatic) it is Windows-1251 for Cyrillic text and Windows-1252 for other 8-bit text.
- **Edit** in the Text view changes the text; **Apply** writes it back to the table in the chosen encoding (so changing
  the encoding before Apply converts the text), and **Discard** drops the changes. A character the encoding has no code
  for is reported, and nothing is written. Editing needs an editable result (its ROWID or a unique key, as for
  [editing data](#editing-data)) and a value of at most 1 MB; like a grid save, the change is committed in auto-commit
  mode and otherwise joins the open transaction.
- **Line breaks** in the Text view shows what ends the text's lines: **CRLF** (Windows), **LF** (Linux, macOS) or **CR**
  (Mac OS 9). An edit keeps them. Choose another one, and **Apply** writes the text with all its line breaks changed to
  it. **Mixed** means the text has more than one kind: they stay as they are, and new lines get LF, unless you choose one
  for all of them. (A diff applied to a text that mixes CRLF with others changes them all to the most frequent one; the
  window says so before you apply it.)
- **Open diff…** in the Text view takes a `.diff` or `.patch` file and shows the whole text before and after its changes
  in two panels, with **Previous change** / **Next change**. **Apply** writes the result to the table as after an edit,
  **Edit** lets you adjust it first, and **Discard** leaves the text as it was. A change is found even when its lines
  have moved, and changes the text has already are skipped. If one does not fit, the window says where, shows the diff
  itself, and nothing can be written. Of a diff of several files the one that fits is taken; the list beside its name has
  the others. The diff has its own **Encoding** list: it starts with UTF-8 or UTF-16 when the diff is in one of them, and
  otherwise with the encoding of the field's text. If the lines of the diff read wrong or do not fit, choose another one.
- **Open file…** puts a file's content in the field, whatever the file is (up to 256 MB). The window shows the file first,
  as hex, text or an image; **Apply** then writes it to the table, and **Discard** leaves the field as it was.
  **Compare** shows the field's text and the file's in two panels with the differences marked (both must be texts of at
  most 1 MB). Like an edit, writing needs an editable result and is committed in auto-commit mode only; comparing works
  for any result. A NULL BLOB opens in the window too, so that a file can be put there.
- When a text file or a diff is in another encoding than the field's text, or has other line breaks, **Apply** asks what
  the field gets: **Keep** converts the text to what the field has now, **Replace** gives the whole text the file's. The
  encoding and the line breaks are chosen separately. Nothing is asked when they are the same, when the field is empty
  or is not a text, or about an encoding that makes no difference (a file or a field of ASCII characters alone); the
  file is then written byte for byte. If the encoding kept has no code for a character of the file, the question says so
  and nothing is written.
- It reads up to 16 MB for viewing, in 1 MB parts; **Save to file…** reads the rest and writes the whole value to a
  file (in the web version, a download).
- The result keeps its BLOBs readable until the query is run again or its tab is closed; then the window closes.

BLOB cells are not edited in the grid (their content is, in the window), and copying one copies its size (CSV) or its
label (tab-separated text).

**CLOB values.** A CLOB (or NCLOB) cell shows its text, which can be edited in the cell like any other (right-click:
**Edit**). For long or multi-line texts, double-click the cell (or right-click: **Open in text editor…**): the same
window opens with the whole text, and **Edit** / **Apply** write it back to the table, as for a BLOB (the result must be
editable, and the text at most 1 MB in UTF-8). **Line breaks** changes them to CRLF, LF or CR. **Open diff…** changes
the text by a diff file. **Open file…** puts a text file's text there (up to 16 MB), and **Compare** shows the two side
by side. Choose the **Encoding** of the file or the diff if it reads wrong; the database keeps the text in its own
character set, so **Apply** asks only about line breaks, when the file's are not the field's.
The grid then shows the new text. A NULL CLOB is edited in the cell, or opened in the window from its menu.

## Editing data

The grid is editable when the query selects from a single table and includes its ROWID or all columns of a primary
key, unique constraint or unique index. A table's Data section selects the ROWID in a hidden column (not shown or
copied), so it is editable even without a key; tables that have no ROWID, such as external tables, open read-only.

- Double-click a cell (or right-click: Edit, Set NULL, Revert); changed values are shown in another color.
- **Add row** and **Delete rows** (the rows of the selected cells) are pending, like cell edits.
- Numbers and dates are typed in the [regional formats](#settings) (`20.11.2026 14:05:09`, `1 234,5`); the seconds or
  the whole time can be left out (midnight). The database's own form (`2026-11-20 14:05:09`, `1234.5`) works too.
- A DATE or TIMESTAMP cell being edited has a calendar button at its right (or press Alt+Down): set the time, then
  click a day, or **Today** for today's date with that time; **Now** takes the current date and time. Esc closes the
  calendar.
- **Save** writes everything back in one transaction and reruns the query; **Revert** discards the changes.

## Transactions

In the status bar choose **Auto-commit** (every statement and grid save is committed; the default) or **Manual commit**
(changes stay uncommitted until Commit, F10, or Rollback, Shift+F10). "Transaction open" is shown while there are
uncommitted changes or row locks.

After a rollback, with the button or a ROLLBACK statement, the grids you saved changes from in that transaction are read
again, as their values are no longer in the database. A grid with changes not saved yet is left as it is, with a note,
and read again once you save or revert them. Other grids are not read again: use **Refresh** (or F5) if they were read
while the transaction was open.

With Auto-commit a mistaken change cannot be rolled back. In both modes, statements that create, change or drop objects
(compiling a source and applying table changes too) are committed by Oracle at once, along with any open transaction.

## Table editor

Right-click a table in the object browser for **Edit table…** / **New table…** (or use the New table… button). The
editor edits:

- the table name and comment;
- columns: primary key, name, type, not null, default, comment;
- unique, check and foreign key constraints (the primary key and NOT NULL constraints are listed there too, but set
  on the columns);
- indexes: columns or expressions, ASC / DESC, unique (the indexes of the primary key and unique constraints are
  listed too, but managed through the constraints);
- storage (Storage tab): compression, parallel degree, tablespace, PCTFREE / PCTUSED, logging, INITRANS, buffer mode,
  freelists and extents.

It shows the DDL it will run and runs it with **Apply** (dropping columns asks first). A changed constraint or index is
dropped and created again; a renamed one is renamed. Indexes backing the primary key and unique constraints are
managed through those constraints. On an existing table, a new tablespace, initial extent or min extents moves the
table (`ALTER TABLE ... MOVE ... UPDATE INDEXES`). Partitioning and privileges are not edited.

## Search in source

"Search in source…" (object browser) finds text in the source of your packages, package bodies, procedures,
functions, triggers, types and views (line by line, first 1000 lines). Click a line to open the object at it. The
tab is opened again at the next login with the text and Match case it had; they are written to disk as soon as they
change, so they survive a crash or power loss too.

## PL/SQL debugger

The debugger talks to the database through DBMS_DEBUG, Oracle's built-in PL/SQL debug package: one session runs the
program, another drives it. It needs nothing installed or opened on the server (no JDWP, no network port to the
client). Right-click a procedure, function, package, trigger or type in the object browser and
choose **Debug…**. Fill in the generated test script, click left of a line number to set breakpoints, then:

| Key | Action |
|---|---|
| F9 | Start / Run |
| F7 | Step into |
| F8 | Step over |
| Shift+F8 | Step out |

Watches, the call stack and DBMS_OUTPUT are shown on the right. It needs the DEBUG CONNECT SESSION privilege;
"Compile with debug information" recompiles the unit with `ALTER ... COMPILE DEBUG` when it has no debug information
yet. Without breakpoints, Start stops at the first call. **Stop** aborts the program, and also gives up waiting while
it runs. The debugger opens three extra sessions with your login (the program's, the debugger's and one for reading
the source); changes made by the debugged code are rolled back.

## Scheduler jobs

Choose **JOB** in the object browser to list your Scheduler (DBMS_SCHEDULER) jobs. Double-click one to open its tab, or
click **New job…** to create one.

**Details** is a form with the job's settings:

| Field | Meaning |
|---|---|
| Runs | An action (job type and action: a PL/SQL block, a stored procedure, an executable, a chain, a script), or a program |
| When | Start date, repeat interval and end date, or a named schedule. Dates are `YYYY-MM-DD HH24:MI:SS`, optionally followed by a time zone (`Europe/Kiev`, `+02:00`). An empty start date means "as soon as the job is enabled"; an empty interval runs the job once |
| Repeat interval | Calendar syntax (`FREQ=DAILY; BYHOUR=2`) or a date expression; the ▾ menu has common examples |
| Job class, Enabled, Drop when done, Comments | As in DBMS_SCHEDULER |

Under the form is the PL/SQL that **Create** or **Apply** (or F5) will run: a DBMS_SCHEDULER.CREATE_JOB call for a new
job, and SET_ATTRIBUTE calls for changes. An enabled job is disabled while it changes and enabled again afterwards.
**Revert** discards the changes. Below that are the job's state, run and failure counts, last start and run time,
and next run.

The buttons above the sections:

- **Run now** starts the job at once, in the background (as the scheduler would), whatever its schedule.
- **Enable** / **Disable** turns its schedule on or off.
- **Stop** stops a running job.
- **Drop…** deletes the job after asking.

**Run log** lists the job's runs from USER_SCHEDULER_JOB_RUN_DETAILS, newest first, in the result grid (filter, sort,
copy), with their errors and output on Oracle 12.2 and later. Its times are shown in the session's time zone: they are
converted on the server, because Oracle Instant Client cannot read time zone names from a database whose time zone
file is newer than its own (ORA-01805). **SQL** shows the DBMS_SCHEDULER calls that create the job, from DBMS_METADATA.

Every DBMS_SCHEDULER call commits the session's transaction. While a transaction is open (uncommitted changes in
manual commit mode), these buttons are disabled: commit or roll back first.

Not covered yet: job arguments, chains' steps, credentials, job classes and windows.

## Tabs and closing

Drag a tab to another place among the tabs to reorder them: a line shows where it goes when you let go.

Close a tab with the "x" on it, a middle-click or its right-click menu. A tab with typed SQL, unsaved grid edits,
unapplied table or job changes or a debug session asks first, and so does closing the desktop window (listing those
tabs, and offering commit or rollback for an open transaction).

## Settings

**Settings** in the status bar sets the interface language: English (the default), Ukrainian, German, French,
Italian or Spanish. It changes at once and is remembered. Oracle's own messages stay in the language of the database
session (see "Oracle session language and territory" below), and SQL keywords, object types and names are not
translated.

It also sets how many rows a query fetches at first and per "Fetch next" ("Rows to fetch",
500 by default, 10 to 100,000; the same value as "Page size" on the result bar), the encoding the
[BLOB viewer](#query-results) opens texts in when they are not UTF-8 ("BLOB text encoding"; Automatic by default),
and how the data grid shows dates, times and numbers:

| Format | Example |
|---|---|
| From the system (default) | chosen from the system's language and region (the browser's in the web version) |
| ISO 8601 | 2026-11-20 14:05:09, 1234.5 |
| Day.Month.Year | 20.11.2026 14:05:09, 1234,5 |
| Day/Month/Year | 20/11/2026 14:05:09, 1234,5 |
| Month/Day/Year | 11/20/2026 2:05:09 PM, 1234.5 |
| Custom | the fields as you edit them |

The **Date** pattern uses `YYYY`, `YY`, `MM` and `DD`; the **Time** pattern uses `HH24` (0-23), `HH` (1-12), `MI`, `SS` and
`AM` (empty: no time). Fractional seconds of TIMESTAMP values follow the seconds, and a time zone is shown after the
time. You can also set the decimal separator, digit grouping (thousands) and whether DATE values at 00:00:00 are shown
without the time. A sample in the window shows the result, and the grid changes at once.

The formats only change what is shown. Values are edited and saved in the database's own form (`2026-11-20 14:05:09`,
`1234.5`), and so is CSV. Ctrl+C (tab-separated text, for spreadsheets) copies the values as shown.

**Oracle session language and territory.** The same window sets the session's `NLS_LANGUAGE` and `NLS_TERRITORY`, like
the `NLS_LANG` setting does (for example UKRAINIAN / UKRAINE). They decide how Oracle
itself turns dates and numbers into text: with territory UKRAINE, `TRIM(hire_date)` or `TO_CHAR(hire_date)` give
`01.12.2026` instead of `01-DEC-26`. They also set how text sorts and the language of Oracle's messages. Type a name
or pick one from the list (▾); **From the system** fills in the ones matching your locale, and **Database default**
(empty fields) leaves the database's own. They are applied when you connect and when the Settings window closes.

These settings do not change how the grid saves values or filters by a cell's value: edited dates, timestamps and
numbers are always read in the grid's form (`2026-11-20 14:05:09`, `1234.5`), whatever the language and territory.

## About

**About** at the right of the status bar shows the version, the licence (with the MIT and Apache texts), the
project page and a link to the third-party licences.

**Check for updates** there asks GitHub for the latest release and says whether RustOra is up to date; when a newer
version is out, **Download** opens its release page. RustOra contacts GitHub only when that button is clicked.

## Running on Linux and Windows

### Linux (AppImage)

The AppImage bundles Oracle Instant Client. Instant Client needs libaio on the machine (the package `libaio1`, or
`libaio1t64` on Debian 13, Ubuntu 24.04, Linux Mint 22 and newer).

**`libaio.so.1: cannot open shared object file`** when connecting (error DPI-1047) means that libaio is missing, or that
it is there under its new name: `libaio1t64` installs it as `libaio.so.1t64`, but Instant Client looks for
`libaio.so.1`. The AppImage finds it under both names (version 0.14.2 and older only under the old one). With those
versions, or when RustOra is built from source, add a link with the old name:

```sh
sudo apt install libaio1t64
sudo ln -s libaio.so.1t64 /usr/lib/x86_64-linux-gnu/libaio.so.1
```

### Windows (64-bit)

A single .exe (no console window, icon embedded) that needs only standard Windows DLLs to start. To connect, it needs
the 64-bit Oracle Instant Client (`oci.dll`) on `PATH` or next to the .exe, plus the Visual C++ runtime Instant Client
requires.

It comes as an installer, `rustora-<version>-windows-x64.msi`, and as a zip. The installer puts the .exe and the
licence files into `C:\Program Files\RustOra` for all users (so it asks for administrator rights), adds RustOra to
the Start menu, and replaces an older version when a newer one is installed; RustOra is removed in *Settings → Apps*.
With the installer, Instant Client is best put on `PATH`. The zip needs no installing: unzip it anywhere, Instant
Client's DLLs can go next to the .exe.

### Windows (32-bit)

The 32-bit build is meant for 32-bit Windows 10 PCs; on 64-bit Windows (Windows 11 is 64-bit only) use the 64-bit
build. It needs the 32-bit Oracle Instant Client (a 32-bit program cannot load the 64-bit one). Its installer,
`rustora-<version>-windows-x86.msi`, works like the 64-bit one (into `Program Files (x86)` on 64-bit Windows, with
the Start menu shortcut "RustOra (32-bit)"); the two are separate programs to Windows, so one does not replace the
other.

It draws with Vulkan (wgpu's DirectX 12 backend fails to build egui's shaders in 32-bit programs), so it needs a GPU
driver with 32-bit Vulkan; `rustora.exe --opengl` needs 32-bit OpenGL 2.0+ instead. In virtual machines (VirtualBox
and the like) neither is usually available, and the 32-bit build cannot open its window: it reports the error in a
message box. `WGPU_BACKEND` (`vulkan`, `dx12`, `opengl`) and `WGPU_VALIDATION` override its choice.

### Graphics problems

If the window cannot open because of a graphics error (virtual machines, remote desktops, Wine), start RustOra with
`--opengl` (or set `RUSTORA_RENDERER=glow`). On Windows the error is shown in a message box.

## Building from source

Requires Rust 1.95 or newer (`rustup update stable`) and Oracle Instant Client to run.

### Desktop

```sh
cargo run -p ui --release
```

The desktop build links the Oracle code (`db` crate) directly: no server, no network port. It needs Oracle Instant
Client on `LD_LIBRARY_PATH`.

### AppImage

```sh
INSTANTCLIENT_DIR=/path/to/instantclient_23_x ./packaging/build-appimage.sh
```

Produces `RustOra-x86_64.AppImage` in the project folder with Instant Client bundled (get "Basic" or "Basic Light" for Linux x86-64 from
Oracle and unzip it). Build on an old distribution (e.g. Ubuntu 22.04) for glibc compatibility. On a newer one the
script keeps the program to glibc 2.39 at most (on x86-64 it asks for the old versions of the float functions that
2.43 renewed), and it stops if the program would need a newer one. Instant Client is redistributed under Oracle's own
licence: read it before publishing an AppImage.

### Windows (cross-compiled on Linux)

```sh
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64 binutils-mingw-w64-x86-64
./packaging/build-windows.sh       # -> target/windows/rustora.exe
```

32-bit:

```sh
rustup target add i686-pc-windows-gnu
sudo apt install gcc-mingw-w64-i686 binutils-mingw-w64-i686
./packaging/build-windows.sh 32    # -> target/windows32/rustora.exe
```

The scripts put the licence files and the third-party notices next to the .exe.

The MSI installer of a build is made with `wixl` (msitools) from `packaging/rustora.wxs`:

```sh
sudo apt install wixl
./packaging/build-msi.sh           # -> target/windows/rustora.msi (after build-windows.sh)
./packaging/build-msi.sh 32        # -> target/windows32/rustora.msi (after build-windows.sh 32)
```

### Third-party notices

`THIRD-PARTY-LICENSES.txt` is regenerated by `python3 packaging/third-party.py`; the packaging scripts run it.

### Translations

The interface's translations are gettext PO files in `ui/i18n/`, one per language, which PO editors such as Poedit
open. [ui/i18n/README.md](../ui/i18n/README.md) explains how to translate, how to bring the files up to date after
changing texts in the code (`cargo test -p ui update_translation_files -- --ignored`), and how to add a language.

## Web version

```sh
rustup target add wasm32-unknown-unknown && cargo install trunk
(cd ui && trunk build --release)   # outputs ui/dist
cargo run -p server                # serves the UI and the API at http://127.0.0.1:8080
```

The server is an HTTP gateway for the web build only; it needs Oracle Instant Client.

**Security:** the server holds database sessions in memory. Bind it to localhost, or put it behind TLS and
authentication before exposing it.

## Making a release

`packaging/release.sh` builds every release file in one go: it runs the tests, then builds the Linux AppImage and the
64- and 32-bit Windows .exe (zipped with the licence files, and as MSI installers), and writes `SHA256SUMS.txt`. The
files go to `target/release-files/<version>/`:

- `rustora-<version>-linux-x86_64.AppImage`
- `rustora-<version>-windows-x64.msi` and `rustora-<version>-windows-x64.zip`
- `rustora-<version>-windows-x86.msi` and `rustora-<version>-windows-x86.zip`
- `SHA256SUMS.txt`

The version comes from `[workspace.package] version` in the root `Cargo.toml`, shared by all crates. To make a release:

1. Raise `version` in `Cargo.toml`, commit and push.
2. Build and publish:

   ```sh
   INSTANTCLIENT_DIR=/opt/oracle/instantclient_21_9 ./packaging/release.sh --publish
   ```

   `--publish` first checks that the working tree is clean, you are on `main` and the tag `v<version>` does not exist
   yet. After the build it tags the commit, pushes `main` and the tag, and creates a **draft** GitHub release with
   the files (it needs the GitHub CLI, `gh`, logged in).
   The release notes are written from the commit messages since the previous release (see below); `--notes FILE`
   uses your own Markdown file instead.
3. Open the draft on GitHub, check it, and press **Publish release**.

Without `--publish` the script only builds the files. `--no-32` skips the 32-bit Windows build.

### Release notes

`packaging/release-notes.sh` writes short notes: a "What's changed" list made of the subjects of the commits since
the previous release tag, the download files with what each needs, and a link to the full changelog. Commits that
only change the version ("Version 0.1.1", "Release 0.2.0") are left out, so a clear first line in each commit message
makes good notes. `release.sh` saves them as `target/release-files/<version>-notes.md`; to preview them at any time:

```sh
./packaging/release-notes.sh
```

You can still edit the notes in the draft on GitHub before publishing it.

