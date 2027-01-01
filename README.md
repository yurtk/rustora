<p align="center">
  <img src="packaging/icon.png" alt="RustOra" width="96">
</p>

<h1 align="center">RustOra</h1>

<p align="center">
  A fast, native Oracle database client for developers, written in Rust.
</p>

<p align="center">
  <a href="https://github.com/yurtk/rustora/releases/latest"><img src="https://img.shields.io/github/v/release/yurtk/rustora?include_prereleases" alt="Release"></a>
  <a href="#license"><img src="https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue" alt="License: MIT OR Apache-2.0"></a>
  <img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20Web-lightgrey" alt="Platforms: Linux, Windows, Web">
  <img src="https://img.shields.io/badge/status-alpha-orange" alt="Status: alpha">
</p>

---

RustOra is a desktop IDE for Oracle: write and run SQL, browse and edit data, change tables, and edit, compile and
debug PL/SQL. It is a single self-contained program and also runs in the browser.

<p align="center">
  <a href="docs/images/editor.png"><img src="docs/images/editor.png" alt="The SQL editor with a query, its result in the grid below, and the object browser with the schema's tables" width="100%"></a>
</p>

<table>
  <tr>
    <td width="33%"><a href="docs/images/debugger.png"><img src="docs/images/debugger.png" alt="The PL/SQL debugger stopped at a breakpoint, with watches and the call stack"></a></td>
    <td width="33%"><a href="docs/images/table-editor.png"><img src="docs/images/table-editor.png" alt="The table editor in the light theme, with changed columns and the SQL to apply"></a></td>
    <td width="33%"><a href="docs/images/diff.png"><img src="docs/images/diff.png" alt="A package body in the database beside the same one with a diff's changes"></a></td>
  </tr>
  <tr>
    <td align="center">PL/SQL debugger</td>
    <td align="center">Table editor, light theme</td>
    <td align="center">A diff shown in the whole package</td>
  </tr>
</table>

## Features

- **SQL editor**: syntax highlighting, line numbers, completion of table and column names and Oracle functions, find / replace,
  formatter, "Open declaration", an outline of package procedures and functions (jump between specification and body),
  open and save files, with diffs shown before / after in two panels; compare a file with the object's source in the database; run the statement at the cursor (F5, Ctrl+Enter) or the whole text as a script (Shift+F5), with what they print (DBMS_OUTPUT); bind variables.
- **Result grid**: keyboard navigation, sorting and filtering from the column header, paging, copy as TSV / CSV, and a
  record view that shows one row at a time.
- **BLOB and CLOB viewer**: images, text (UTF-8, UTF-16 and European code pages, editable, long CLOB texts too) and
  hex, read on demand, with Save to file.
- **Data editing**: edit cells, add and delete rows, and save everything in one transaction.
- **Object browser** with invalid objects marked: tables and views with Columns / Data / Triggers / Details / SQL tabs; materialized views, sequences,
  synonyms and database links with their details; DDL and source of other objects, edited and
  compiled in place; and the database's public synonyms and links, recycle bin, tablespaces and users.
- **Table editor**: columns, constraints, indexes and storage, with a preview of the DDL.
- **PL/SQL debugger**: breakpoints, stepping, watches, call stack and DBMS_OUTPUT, through Oracle's DBMS_DEBUG
  package (the database's own debug protocol; no JDWP or listener setup needed).
- **Scheduler jobs**: create, change, run, enable / disable, stop and drop DBMS_SCHEDULER jobs, and see their run log.
- **Search in source** across packages, procedures, functions, triggers, types and views.
- **Transactions**: auto-commit or manual commit, with Commit / Rollback.
- **Long queries**: elapsed time, a Stop button and the total run time.
- **Interface languages**: English, Ukrainian, German, French, Italian and Spanish, picked in Settings.
- **Regional formats**: dates, times and numbers in the grid follow your system's locale or a format you choose.
- **Sessions**: open tabs are saved per login and restored on the next connect.
- **Saved passwords** in the system credential store, never in a settings file.

## Download

Get the latest version from [**Releases**](https://github.com/yurtk/rustora/releases).

| Platform | File | Requirements |
|---|---|---|
| Linux x86-64 | `rustora-<version>-linux-x86_64.AppImage` | `libaio` (Oracle Instant Client is included) |
| Windows 10 / 11, 64-bit | `rustora-<version>-windows-x64.msi` (installer) or `.zip` | [Oracle Instant Client](https://www.oracle.com/database/technologies/instant-client/winx64-64-downloads.html) (64-bit) on `PATH` or next to the .exe |
| Windows 10, 32-bit | `rustora-<version>-windows-x86.msi` (installer) or `.zip` | 32-bit Oracle Instant Client; see the [guide](docs/GUIDE.md#windows-32-bit) |

The Windows installer puts RustOra into `Program Files\RustOra` with a Start menu shortcut (it asks for administrator
rights) and installs a newer version over an older one; uninstall it in *Settings → Apps*. The zip holds the same
program to run from any folder.

On Linux:

```sh
chmod +x rustora-*-linux-x86_64.AppImage
./rustora-*-linux-x86_64.AppImage
```

Connect with your user, password and a connect string such as `host:1521/SERVICE`.

If the window does not open because of a graphics error (virtual machines, remote desktops), start RustOra with
`--opengl`.

## Documentation

The [user guide](docs/GUIDE.md) describes every feature and keyboard shortcut, and has notes on the 32-bit Windows build,
building from source and the web version.

## Building from source

Requires [Rust](https://rustup.rs) 1.95 or newer and [Oracle Instant Client](https://www.oracle.com/database/technologies/instant-client.html).

```sh
git clone https://github.com/yurtk/rustora.git
cd rustora
cargo run -p ui --release
```

Packaging scripts build the AppImage (`packaging/build-appimage.sh`) and cross-compile the Windows .exe on Linux
(`packaging/build-windows.sh`), and `packaging/release.sh` builds all release files at once. See [Building from source](docs/GUIDE.md#building-from-source) and
[Web version](docs/GUIDE.md#web-version) in the guide.

### Project layout

| Crate | Purpose |
|---|---|
| `ui` | The application ([egui](https://github.com/emilk/egui) / eframe), desktop and web |
| `db` | Oracle access through [rust-oracle](https://github.com/kubo/rust-oracle) |
| `common` | Types and SQL helpers shared by the others |
| `server` | HTTP gateway for the web version |

## Contributing

Bug reports and pull requests are welcome: please open an [issue](https://github.com/yurtk/rustora/issues) first for
larger changes. Before submitting, run `cargo test --workspace`.

## License

RustOra is licensed under either of

- MIT license ([LICENSE-MIT](LICENSE-MIT)), or
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option. Unless you explicitly state otherwise, any contribution you submit for inclusion in RustOra shall be
dual licensed as above, without any additional terms or conditions.

The crates RustOra is built from keep their own permissive licences; their notices are collected in
[THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

Oracle Instant Client is not part of RustOra and is not open source. Users install it themselves, except in the
AppImage, which bundles it unmodified under Oracle's own licence (its licence files are inside).

"Oracle" is a trademark of Oracle Corporation. RustOra is not affiliated with or endorsed by Oracle.
