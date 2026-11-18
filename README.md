# RustOra – a PL/SQL Developer-style Oracle client in Rust (egui)

Requires: Rust 1.95 or newer (egui/eframe 0.37 MSRV; `rustup update stable`), Oracle Instant Client (runtime, for the server), and for web: `rustup target add wasm32-unknown-unknown && cargo install trunk`.

## Desktop (stand-alone, no network port)
    cargo run -p ui --release
The desktop build links the Oracle code (`db` crate) directly; no server, no sockets. Needs Oracle Instant Client on LD_LIBRARY_PATH.

## AppImage
    INSTANTCLIENT_DIR=/path/to/instantclient_23_x ./packaging/build-appimage.sh
Produces RustOra-x86_64.AppImage with Instant Client bundled. Build on an old distro (e.g. Ubuntu 22.04) for glibc
compatibility. Instant Client needs libaio on the target machine (`libaio1` / `libaio1t64`). Check Oracle's license
terms before redistributing Instant Client.

## Windows (.exe, cross-compiled on Linux)
    rustup target add x86_64-pc-windows-gnu
    sudo apt install gcc-mingw-w64-x86-64 binutils-mingw-w64-x86-64
    ./packaging/build-windows.sh       # -> target/windows/rustora.exe
A single .exe (no console window, icon embedded); it needs only standard Windows DLLs to start. To connect, the
Windows machine needs the 64-bit Oracle Instant Client (oci.dll) on PATH or next to the .exe, plus the Visual C++
runtime Instant Client requires. If the window cannot open because of a graphics error (virtual machines, remote
desktops), start it with `rustora.exe --opengl` (or set RUSTORA_RENDERER=glow); the error is shown in a message box.

32-bit Windows:

    rustup target add i686-pc-windows-gnu
    sudo apt install gcc-mingw-w64-i686 binutils-mingw-w64-i686
    ./packaging/build-windows.sh 32    # -> target/windows32/rustora.exe

It needs the 32-bit Oracle Instant Client (a 32-bit program cannot load the 64-bit one; Oracle's last 32-bit Windows
Instant Client is 19c, which still connects to current databases) and Windows 10 or newer, like the 64-bit build.
The 32-bit build is meant for 32-bit Windows 10 PCs; on 64-bit Windows (Windows 11 is 64-bit only) use the 64-bit
build. It draws with Vulkan (wgpu's DirectX 12 backend fails to build egui's shaders in 32-bit programs), so it
needs a GPU driver with 32-bit Vulkan; `rustora.exe --opengl` needs 32-bit OpenGL 2.0+ instead. In virtual machines
(VirtualBox and the like) neither is usually available, and the 32-bit build cannot open its window: there it
reports the error in a message box. WGPU_BACKEND (vulkan, dx12, opengl) and WGPU_VALIDATION override its choice.

## Web
    (cd ui && trunk build --release)   # outputs ui/dist
    cargo run -p server                # HTTP gateway (web only): serves UI + API at http://127.0.0.1:8080

Connect with user / password / `host:1521/SERVICE`, as Normal, SYSDBA or SYSOPER ("Save password", desktop only, keeps
the password in the system credential store: Secret Service / Windows Credential Manager, never in the settings file). The open tabs are remembered per login (user and connect string) and opened again on that login's next connect: SQL editors with their text (typed but unsaved text stays marked), table and view tabs with their section and Data filter, table structure editors (reloaded from the database) and Search in source; results, unsaved grid changes and debug tabs are not kept. The SQL text is stored in the settings file (the browser's local storage on the web). Pick an object type, double-click a table or view to open its tab (Columns, Data and SQL sections; a view's data is read-only, and its SQL can be edited there in the SQL editor (line numbers, completion, find / replace, formatter): Apply or F5 runs it to replace the view, Revert discards the edits), or any other object to open its DDL/source
(via DBMS_METADATA), edit, and press F5 to compile (compile errors come from USER_ERRORS). In a SQL tab, F5 runs the
statement (SELECT shows a grid; DDL/DML/PL-SQL is executed).
Transactions: in the status bar choose Auto-commit (every statement and grid save is committed; the default) or
Manual commit (changes stay uncommitted until Commit, F10, or Rollback, Shift+F10; "Transaction open" is shown while
there are uncommitted changes or row locks). A query returns its first "Page size" rows
(500 by default, set at the right of the result bar); "Fetch next" reads the next page from the still-open cursor and
"Fetch all" reads the rest, up to 100,000 rows in the grid.
Completion: after two letters of a table name (after FROM, JOIN, INTO, UPDATE, USING or a comma in the FROM list)
the editor offers your tables and views; column names are offered for the tables of the statement (after `alias.`
or while typing in a column position). Ctrl+Space opens the list at any time; Up/Down, Enter/Tab, Esc.
Right-click a name in the editor (`EMP`, `HR.EMP`, `PKG.PROC`, a synonym) and choose "Open declaration" to open the
object's DDL (a package's or type's specification) in a new tab; for a package member it jumps to the member. Names
are resolved by Oracle (DBMS_UTILITY.NAME_RESOLVE); objects of other users open as plain SQL tabs.
Files: Open… (Ctrl+O), Save (Ctrl+S) and Save as… (Ctrl+Shift+S) above the editor; `*` on a tab marks unsaved text. Files
are UTF-8 (other encodings are refused rather than corrupted) and keep their line ends. In the web build, Open uses the
browser's picker and Save downloads the file.
In the editor, Ctrl+F opens find (Ctrl+H find and replace): matches are highlighted, Enter / F3 goes to the next,
Shift+Enter / Shift+F3 to the previous, "Aa" matches case, Esc closes the bar.

Close a tab with the "x" on it, middle-click or its right-click menu; a tab with typed SQL, unsaved grid edits, unapplied
table changes or a debug session asks first, and so does closing the desktop window (listing those tabs, and offering
commit or rollback for an open transaction).

"Search in source…" (object browser) finds text in the source of your packages, package bodies, procedures,
functions, triggers, types and views (line by line, first 1000 lines); click a line to open the object at it.

Debugging (DBMS_DEBUG): right-click a procedure, function, package, trigger or type in the object browser and
choose "Debug…". Fill in the generated test script, click left of a line number to set breakpoints, then Start
(F9); Step into (F7), Step over (F8), Step out (Shift+F8), Run (F9), Stop. Watches, call stack and DBMS_OUTPUT are
shown on the right. Needs the DEBUG CONNECT SESSION privilege; "Compile with debug information" recompiles the
unit with ALTER ... COMPILE DEBUG first. The debugger opens two extra sessions with your login; changes made by the
debugged code are rolled back.
The grid is editable when the query selects from a single table and includes its ROWID or all columns of a primary
key / unique constraint / unique index: double-click a cell (or right-click: Edit, Set NULL, Revert), changed values
are shown in another color, and Save writes them back in one transaction. A table's Data section selects the ROWID in a hidden column (not shown or copied), so it is editable even without a key; tables that have no ROWID, such as external tables, open read-only. While a statement runs, the status line counts the seconds and a Stop button interrupts it (Oracle's break: the statement fails with ORA-01013 and the session stays usable; earlier uncommitted work in a manual-commit transaction is kept), as it does for a fetch, a view's Apply and the table editor's Apply; when it ends, it shows how long it took (as seen by the app, including the network round trip). Right-click a column name for its menu: Sort ascending / descending (the database sorts all the rows: the query is wrapped as SELECT * FROM (query) ORDER BY n; ↑ / ↓ marks the column) and Remove sorting; Filter by the value of the column's selected cell (= or <>, IS NULL / IS NOT NULL for NULL), Filter by this column… (its name goes into the filter bar, to type the condition after it) and Remove filter. Filters are added with AND; a new query starts unsorted and unfiltered. The Filter bar above a result (and a table's Data section) reruns the query with a WHERE condition on its columns. On
editable results, Add row and Delete rows (the rows of the selected cells) are pending, like cell edits, until Save, which
applies everything in one transaction and reruns the query; Revert discards them.
Record (or Tab) shows the result one row at a time, as a list of its columns and values, like DBeaver's record mode: Up / Down go through the columns, Left / Right or PageUp / PageDown and the « ‹ › » buttons to the first / previous / next / last row; its values are selected, edited and copied as in the grid, and Tab goes back to the grid at the same cell. Select cells by clicking, dragging or Shift+clicking, or a whole column by its name (Ctrl+A all, Esc none), or from the keyboard: arrows move the cell cursor (Shift extends the selection), Home / End go to the row's first / last column, Ctrl+Home / Ctrl+End to the first / last cell, PageUp / PageDown by a screenful; Enter or F2 edits the cell. Ctrl+C
copies them as tab-separated text that pastes as a block into spreadsheets; the right-click menu also copies them
with column names or as CSV, and copies a row or the whole result as CSV.

Tables: right-click a table in the object browser for "Edit table…" / "New table…" (or use the New table… button).
The editor edits the table name and comment, its columns (primary key, name, type, not null, default, comment),
its unique / check / foreign key constraints and its indexes (columns or expressions, ASC/DESC, unique), shows the
DDL it will run, and runs it with Apply (dropping columns asks first). A changed constraint or index is dropped and
created again; a renamed one is renamed. Indexes backing the primary key and unique constraints are managed through
those constraints. The Storage tab sets compression, parallel degree, tablespace, PCTFREE/PCTUSED, logging,
INITRANS, buffer mode, freelists and extents; on an existing table, a new tablespace, initial extent or min extents
moves the table (ALTER TABLE ... MOVE ... UPDATE INDEXES). Partitioning and privileges are not edited.

Security: the server holds DB sessions in memory. Bind to localhost or put it behind TLS + auth before exposing it.

## License

RustOra is licensed under either of

- MIT license ([LICENSE-MIT](LICENSE-MIT)), or
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option. Unless you explicitly state otherwise, any contribution you submit for inclusion in RustOra shall
be dual licensed as above, without any additional terms or conditions.

The crates RustOra is built from keep their own licences, all permissive (MIT, Apache-2.0, BSD, Zlib, ISC,
Unicode, UPL for the Oracle driver, and the OFL / Ubuntu Font Licence for egui's built-in fonts). Their notices are
collected in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), regenerated by `python3 packaging/third-party.py`
(the packaging scripts run it, and copy it next to the binaries; the web build serves it with the app).

Oracle Instant Client is not part of RustOra and is not open source: users install it themselves, except in the
AppImage, which bundles it under Oracle's own licence (its licence files are inside); check that licence before
publishing an AppImage. "Oracle" is a trademark of Oracle Corporation; RustOra is not affiliated with or endorsed by
Oracle.
