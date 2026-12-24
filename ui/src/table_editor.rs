//! Table structure editor (a tab of its own): table name and comment; grids of columns (primary key, name, type,
//! not null, default, comment), constraints (unique, check, foreign key) and indexes; storage settings; and the
//! DDL that Apply will run, worked out by `common::table::ddl` from the definition loaded from the database and the edited one.

use crate::i18n::{tr, trf};
use common::table::{ddl, dict_name, size_bytes, ColumnDef, ConKind, ConstraintDef, IndexDef, StorageDef, TableDef};
use eframe::egui::{self, Color32, RichText};

const TYPES: &[&str] = &[
    "VARCHAR2(100)", "NUMBER", "NUMBER(10)", "NUMBER(10,2)", "INTEGER", "DATE", "TIMESTAMP(6)", "CHAR(1)", "CLOB",
    "BLOB", "RAW(16)",
];

pub struct TableEditor {
    /// The table as loaded from the database; None for a table not created yet.
    pub orig: Option<TableDef>,
    pub def: TableDef,
    /// Loading the definition or applying changes.
    pub busy: bool,
    /// Statements waiting for confirmation because they drop columns.
    confirm: Option<Vec<String>>,
    section: Section,
}

#[derive(PartialEq, Clone, Copy)]
enum Section { Columns, Constraints, Indexes, Storage }

pub enum Action { None, Apply(Vec<String>), Reload, /** Interrupt the running Apply or load. */ Stop }

impl TableEditor {
    pub fn loading() -> Self { Self { orig: None, def: TableDef::default(), busy: true, confirm: None, section: Section::Columns } }

    pub fn new_table() -> Self {
        let id = ColumnDef { name: "ID".into(), data_type: "NUMBER(10)".into(), pk: true, ..Default::default() };
        let def = TableDef { name: "NEW_TABLE".into(), columns: vec![id], ..Default::default() };
        Self { orig: None, def, busy: false, confirm: None, section: Section::Columns }
    }

    /// There are changes not applied to the database yet.
    pub fn unsaved(&self) -> bool {
        match &self.orig {
            Some(o) => *o != self.def,
            None => !self.def.name.is_empty() && self.def != Self::new_table().def, // an empty name: still loading
        }
    }

    pub fn loaded(&mut self, def: TableDef) {
        self.orig = Some(def.clone());
        self.def = def;
        self.busy = false;
    }
}

/// A grid text field, in `color` when its value differs from the database.
pub(crate) fn field(text: &mut String, width: f32, color: Option<Color32>) -> egui::TextEdit<'_> {
    let t = egui::TextEdit::singleline(text).desired_width(width);
    match color { Some(c) => t.text_color(c), None => t }
}

/// Draws the editor; returns what the app has to do. `tablespaces` fills the tablespace drop-down.
pub fn show(ui: &mut egui::Ui, ed: &mut TableEditor, tablespaces: &[String]) -> Action {
    let mut action = Action::None;
    let changed = ui.visuals().warn_fg_color;
    let stmts = ddl(ed.orig.as_ref(), &ed.def);
    let pending = stmts.as_ref().is_ok_and(|s| !s.is_empty());

    if ed.busy {
        ui.horizontal(|ui| {
            ui.spinner();
            if ui.button(tr("Stop")).on_hover_text(tr("Interrupt the running statement")).clicked() { action = Action::Stop; }
        });
    }
    ui.add_enabled_ui(!ed.busy, |ui| {
        egui::Grid::new("table_props").num_columns(2).show(ui, |ui| {
            ui.label(tr("Name"));
            ui.add(egui::TextEdit::singleline(&mut ed.def.name).desired_width(300.));
            ui.end_row();
            ui.label(tr("Comment"));
            ui.add(egui::TextEdit::singleline(&mut ed.def.comment).desired_width(600.));
            ui.end_row();
        });
        ui.horizontal(|ui| {
            let s = &mut ed.section;
            ui.selectable_value(s, Section::Columns, trf!("Columns ({})", ed.def.columns.len()));
            let n = ed.def.constraints.len() + column_constraints(&ed.def).len();
            ui.selectable_value(s, Section::Constraints, trf!("Constraints ({})", n));
            ui.selectable_value(s, Section::Indexes, trf!("Indexes ({})", ed.def.indexes.len() + ed.def.key_indexes.len()));
            ui.selectable_value(s, Section::Storage, tr("Storage"));
        });
        ui.horizontal(|ui| {
            let table = dict_name(&ed.def.name);
            match ed.section {
                Section::Columns => if ui.button(tr("Add column")).clicked() {
                    ed.def.columns.push(ColumnDef { nullable: true, ..Default::default() });
                },
                Section::Constraints => if ui.button(tr("Add constraint")).clicked() {
                    ed.def.constraints.push(ConstraintDef::default());
                },
                Section::Indexes => if ui.button(tr("Add index")).clicked() {
                    let name = format!("{table}_IX{}", ed.def.indexes.len() + 1);
                    ed.def.indexes.push(IndexDef { name, ..Default::default() });
                },
                Section::Storage => {}
            }
            let label = tr(if ed.orig.is_some() { "Apply" } else { "Create" });
            if ui.add_enabled(pending, egui::Button::new(label)).on_hover_text(tr("Run the SQL below")).clicked() {
                let s = stmts.clone().unwrap_or_default();
                if s.iter().any(|x| x.contains(" DROP COLUMN ")) { ed.confirm = Some(s); } else { action = Action::Apply(s); }
            }
            if ui.add_enabled(pending, egui::Button::new(tr("Revert"))).on_hover_text(tr("Discard the changes")).clicked() {
                match &ed.orig { Some(o) => ed.def = o.clone(), None => *ed = TableEditor::new_table() }
            }
            if ed.orig.is_some() && ui.button(tr("Reload")).on_hover_text(tr("Load the structure from the database again")).clicked() {
                action = Action::Reload;
            }
        });
        ui.separator();

        let height = (ui.available_height() - 140.).max(120.);
        let (orig, def) = (ed.orig.as_ref(), &mut ed.def);
        match ed.section {
            Section::Columns => columns(ui, orig, def, height, changed),
            Section::Constraints => constraints(ui, orig, def, height, changed),
            Section::Indexes => indexes(ui, orig, def, height, changed),
            Section::Storage => storage(ui, orig.map(|o| &o.storage), &mut def.storage, tablespaces, height, changed),
        }

        ui.separator();
        ui.label(RichText::new(tr(if ed.orig.is_some() { "SQL to apply" } else { "SQL to create the table" })).strong());
        egui::ScrollArea::vertical().id_salt("ddl").show(ui, |ui| match &stmts {
            Ok(s) if s.is_empty() => { ui.weak(tr("No changes")); }
            Ok(s) => { ui.add(egui::Label::new(RichText::new(s.join(";\n") + ";").monospace())); }
            Err(e) => { ui.colored_label(ui.visuals().error_fg_color, e); }
        });
    });

    if let Some(s) = &ed.confirm {
        let drops: Vec<&str> = s.iter().filter_map(|x| x.split(" DROP COLUMN ").nth(1)).collect();
        let mut close = false;
        egui::Modal::new(egui::Id::unique("confirm_drop")).show(ui.ctx(), |ui| {
            ui.heading(tr("Drop columns?"));
            ui.label(trf!("Apply drops {} and the data in it. This cannot be undone.", drops.join(", ")));
            ui.horizontal(|ui| {
                if ui.button(tr("Drop and apply")).clicked() { action = Action::Apply(s.clone()); close = true; }
                if ui.button(tr("Cancel")).clicked() { close = true; }
            });
        });
        if close { ed.confirm = None; }
    }
    action
}

/// Columns grid. Fields that differ from the database are drawn in `changed`.
fn columns(ui: &mut egui::Ui, orig: Option<&TableDef>, def: &mut TableDef, height: f32, changed: Color32) {
    let new_table = orig.is_none();
    let (mut remove, mut swap) = (None, None);
    let n = def.columns.len();
    let is_new: Vec<bool> = def.columns.iter().map(|c| c.orig.is_none()).collect();
    egui::ScrollArea::both().id_salt("columns").max_height(height).show(ui, |ui| {
        egui::Grid::new("columns_grid").striped(true).num_columns(8).show(ui, |ui| {
            for h in ["PK", "Name", "Type", "Not null", "Default", "Comment"] { ui.strong(tr(h)); }
            for _ in 0..2 { ui.strong(""); }
            ui.end_row();
            for (i, c) in def.columns.iter_mut().enumerate() {
                // fields that differ from the database are drawn in the "changed" color
                let before = c.orig.as_deref().and_then(|n| orig?.columns.iter().find(|o| o.name == n));
                let col = |same: bool| if new_table || (before.is_some() && same) { None } else { Some(changed) };
                ui.checkbox(&mut c.pk, "").on_hover_text(tr("Part of the primary key"));
                let k = col(before.is_some_and(|b| b.name == c.name));
                ui.add_sized([130., 20.], field(&mut c.name, 130., k));
                ui.horizontal(|ui| {
                    let k = col(before.is_some_and(|b| b.data_type == c.data_type));
                    ui.add_sized([120., 20.], field(&mut c.data_type, 120., k));
                    ui.menu_button("▾", |ui| {
                        for t in TYPES { if ui.button(*t).clicked() { c.data_type = t.to_string(); ui.close(); } }
                    });
                });
                let mut not_null = !c.nullable;
                let nn = ui.checkbox(&mut not_null, "");
                if before.is_some_and(|b| b.nullable != c.nullable) { nn.highlight(); }
                c.nullable = !not_null;
                let k = col(before.is_some_and(|b| b.default == c.default));
                ui.add_sized([110., 20.], field(&mut c.default, 110., k));
                let k = col(before.is_some_and(|b| b.comment == c.comment));
                ui.add_sized([200., 20.], field(&mut c.comment, 200., k));
                if ui.small_button("✖").on_hover_text(tr("Remove the column (drops it on Apply)")).clicked() { remove = Some(i); }
                ui.horizontal(|ui| {
                    // existing columns keep their position; only new ones can be ordered
                    let can_swap = |a: usize| new_table || (is_new[a] && is_new[a + 1]);
                    if i > 0 && can_swap(i - 1) && ui.small_button("⬆").on_hover_text(tr("Move up")).clicked() { swap = Some(i - 1); }
                    if i + 1 < n && can_swap(i) && ui.small_button("⬇").on_hover_text(tr("Move down")).clicked() { swap = Some(i); }
                });
                ui.end_row();
            }
        });
        ui.add_space(14.); // keep the last row clear of the floating scroll bar
    });
    if let Some(i) = remove { def.columns.remove(i); }
    if let Some(i) = swap { def.columns.swap(i, i + 1); }
}

/// The constraints set on the Columns tab: the primary key (its name, its columns) and each NOT NULL column.
fn column_constraints(def: &TableDef) -> Vec<(String, &'static str, String)> {
    let pk: Vec<&str> = def.columns.iter().filter(|c| c.pk).map(|c| c.name.as_str()).collect();
    let mut v = vec![];
    if !pk.is_empty() {
        let name = if def.pk_name.is_empty() { format!("{}_PK", dict_name(&def.name)) } else { def.pk_name.clone() };
        v.push((name, "Primary key", pk.join(", ")));
    }
    // (a primary key column is NOT NULL through the key)
    v.extend(def.columns.iter().filter(|c| !c.nullable && !c.pk).map(|c| (String::new(), "Not null", c.name.clone())));
    v
}

/// Constraints grid: unique, check and foreign key constraints, after the primary key and NOT NULL ones, which are
/// shown but set on the Columns tab.
fn constraints(ui: &mut egui::Ui, orig: Option<&TableDef>, def: &mut TableDef, height: f32, changed: Color32) {
    let mut remove = None;
    egui::ScrollArea::both().id_salt("constraints").max_height(height).show(ui, |ui| {
        egui::Grid::new("constraints_grid").striped(true).num_columns(8).show(ui, |ui| {
            for h in ["Name", "Type", "Columns", "Condition", "References", "Ref. columns", "On delete"] { ui.strong(tr(h)); }
            ui.strong("");
            ui.end_row();
            let tip = tr("Set on the Columns tab");
            for (name, kind, cols) in column_constraints(def) {
                ui.label(name).on_hover_text(tip);
                ui.label(tr(kind)).on_hover_text(tip);
                ui.label(cols).on_hover_text(tip);
                for _ in 0..4 { ui.weak("—"); }
                ui.weak("").on_hover_text(tip);
                ui.end_row();
            }
            for (i, c) in def.constraints.iter_mut().enumerate() {
                let before = c.orig.as_deref().and_then(|n| orig?.constraints.iter().find(|o| o.orig.as_deref() == Some(n)));
                let k = (orig.is_some() && before != Some(c)).then_some(changed);
                ui.add_sized([150., 20.], field(&mut c.name, 150., k).hint_text(tr("(generated)")));
                egui::ComboBox::from_id_salt(("con_kind", i)).width(90.)
                    .selected_text(tr(match c.kind { ConKind::Unique => "Unique", ConKind::Check => "Check", ConKind::Foreign => "Foreign key" }))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut c.kind, ConKind::Unique, tr("Unique"));
                        ui.selectable_value(&mut c.kind, ConKind::Check, tr("Check"));
                        ui.selectable_value(&mut c.kind, ConKind::Foreign, tr("Foreign key"));
                    });
                let (check, fk) = (c.kind == ConKind::Check, c.kind == ConKind::Foreign);
                let na = |ui: &mut egui::Ui| { ui.weak("—"); };
                if check { na(ui); } else { ui.add_sized([150., 20.], field(&mut c.columns, 150., k).hint_text("A, B")); }
                if check { ui.add_sized([200., 20.], field(&mut c.condition, 200., k).hint_text("SAL > 0")); } else { na(ui); }
                if fk {
                    ui.add_sized([110., 20.], field(&mut c.ref_table, 110., k).hint_text("TABLE"));
                    ui.add_sized([110., 20.], field(&mut c.ref_columns, 110., k).hint_text(tr("(its key)")));
                    egui::ComboBox::from_id_salt(("on_delete", i)).width(90.)
                        .selected_text(if c.on_delete.is_empty() { tr("No action") } else { c.on_delete.as_str() })
                        .show_ui(ui, |ui| {
                            for (v, l) in [("", "No action"), ("CASCADE", "CASCADE"), ("SET NULL", "SET NULL")] {
                                ui.selectable_value(&mut c.on_delete, v.to_string(), tr(l));
                            }
                        });
                } else {
                    na(ui); na(ui); na(ui);
                }
                if ui.small_button("✖").on_hover_text(tr("Remove the constraint (drops it on Apply)")).clicked() { remove = Some(i); }
                ui.end_row();
            }
        });
        ui.add_space(14.);
    });
    if let Some(i) = remove { def.constraints.remove(i); }
}

/// Indexes grid; the indexes backing the primary key and unique constraints come first, shown but managed through
/// the constraints.
fn indexes(ui: &mut egui::Ui, orig: Option<&TableDef>, def: &mut TableDef, height: f32, changed: Color32) {
    let mut remove = None;
    egui::ScrollArea::both().id_salt("indexes").max_height(height).show(ui, |ui| {
        egui::Grid::new("indexes_grid").striped(true).num_columns(4).show(ui, |ui| {
            for h in ["Name", "Unique", "Columns / expressions"] { ui.strong(tr(h)); }
            ui.strong("");
            ui.end_row();
            for k in &def.key_indexes {
                let tip = trf!("Backs the constraint {}: created, changed and dropped with it", k.constraint);
                ui.label(&k.index.name).on_hover_text(&tip);
                ui.add_enabled(false, egui::Checkbox::without_text(&mut k.index.unique.clone())).on_disabled_hover_text(&tip);
                ui.label(&k.index.columns).on_hover_text(&tip);
                ui.weak(&k.constraint).on_hover_text(&tip);
                ui.end_row();
            }
            for (i, x) in def.indexes.iter_mut().enumerate() {
                let before = x.orig.as_deref().and_then(|n| orig?.indexes.iter().find(|o| o.orig.as_deref() == Some(n)));
                let k = (orig.is_some() && before != Some(x)).then_some(changed);
                ui.add_sized([180., 20.], field(&mut x.name, 180., k));
                ui.checkbox(&mut x.unique, "");
                ui.add_sized([320., 20.], field(&mut x.columns, 320., k).hint_text("A, B DESC, UPPER(C)"));
                if ui.small_button("✖").on_hover_text(tr("Remove the index (drops it on Apply)")).clicked() { remove = Some(i); }
                ui.end_row();
            }
        });
        ui.add_space(14.);
    });
    if let Some(i) = remove { def.indexes.remove(i); }
}

/// Storage settings, laid out like Oracle SQL Developer's Storage page. Empty means "not specified".
fn storage(ui: &mut egui::Ui, orig: Option<&StorageDef>, s: &mut StorageDef, tablespaces: &[String], height: f32, changed: Color32) {
    let o = orig.cloned().unwrap_or_default();
    let new_table = orig.is_none();
    // a setting differs from the database when it is set and not the same (sizes compared in bytes)
    let diff = |a: &str, b: &str| !new_table && !b.trim().is_empty() && !a.trim().eq_ignore_ascii_case(b.trim());
    let color = |a: &str, b: &str| diff(a, b).then_some(changed);
    egui::ScrollArea::both().id_salt("storage").max_height(height).show(ui, |ui| {
        egui::Grid::new("storage_grid").num_columns(4).spacing([12., 6.]).show(ui, |ui| {
            ui.label(tr("Table compression"));
            let ch = diff(&o.compression, &s.compression);
            choice(ui, "compression", &mut s.compression, &[("", "(default)"), ("NONE", "No compress"), ("BASIC", "Compress (basic)"),
                ("ADVANCED", "Compress advanced (OLTP)")], ch);
            ui.label(tr("Parallel degree"));
            ui.horizontal(|ui| {
                let numeric = !matches!(s.parallel.as_str(), "" | "NONE" | "DEFAULT");
                let mut mode = if numeric { "DEGREE".to_string() } else { s.parallel.clone() };
                choice(ui, "parallel", &mut mode, &[("", "(default)"), ("NONE", "None"), ("DEFAULT", "Default"), ("DEGREE", "Degree")],
                    diff(&o.parallel, &s.parallel));
                if mode == "DEGREE" {
                    if !numeric { s.parallel = "2".into(); }
                    let k = color(&o.parallel, &s.parallel);
                    ui.add_sized([50., 20.], field(&mut s.parallel, 50., k));
                } else {
                    s.parallel = mode;
                }
            });
            ui.end_row();

            ui.label(tr("Tablespace"));
            ui.horizontal(|ui| {
                let k = color(&o.tablespace, &s.tablespace);
                ui.add_sized([150., 20.], field(&mut s.tablespace, 150., k).hint_text(tr("(default)")));
                ui.menu_button("▾", |ui| {
                    if tablespaces.is_empty() { ui.weak(tr("No tablespaces listed")); }
                    for t in tablespaces { if ui.button(t).clicked() { s.tablespace = t.clone(); ui.close(); } }
                });
            });
            ui.label(tr("Logging"));
            let ch = diff(&o.logging, &s.logging);
            choice(ui, "logging", &mut s.logging, &[("", "(default)"), ("YES", "On"), ("NO", "Off")], ch);
            ui.end_row();

            let num = |ui: &mut egui::Ui, v: &mut String, ov: &str| {
                let k = color(ov, v);
                ui.add_sized([80., 20.], field(v, 80., k));
            };
            ui.label(tr("Percent free"));
            num(ui, &mut s.pct_free, &o.pct_free);
            ui.label(tr("Percent used"));
            num(ui, &mut s.pct_used, &o.pct_used);
            ui.end_row();
            ui.label(tr("Initrans"));
            num(ui, &mut s.ini_trans, &o.ini_trans);
            ui.label(tr("Buffer mode"));
            let ch = diff(&o.buffer_pool, &s.buffer_pool);
            choice(ui, "buffer_pool", &mut s.buffer_pool, &[("", "(default)"), ("DEFAULT", "DEFAULT"), ("KEEP", "KEEP"), ("RECYCLE", "RECYCLE")], ch);
            ui.end_row();
            ui.label(tr("Freelists"));
            num(ui, &mut s.freelists, &o.freelists);
            ui.label(tr("Freelist groups"));
            num(ui, &mut s.freelist_groups, &o.freelist_groups);
            ui.end_row();
        });

        ui.add_space(6.);
        ui.separator();
        ui.strong(tr("Extents"));
        egui::Grid::new("extents_grid").num_columns(4).spacing([12., 6.]).show(ui, |ui| {
            let size_diff = |a: &str, b: &str| !new_table && !b.trim().is_empty() && size_bytes(a) != size_bytes(b);
            ui.label(tr("Initial extent"));
            let k = size_diff(&o.initial, &s.initial).then_some(changed);
            size_field(ui, "initial", &mut s.initial, k);
            ui.label(tr("Next extent"));
            let k = size_diff(&o.next, &s.next).then_some(changed);
            size_field(ui, "next", &mut s.next, k);
            ui.end_row();
            ui.label(tr("Min extents"));
            let k = color(&o.min_extents, &s.min_extents);
            ui.add_sized([80., 20.], field(&mut s.min_extents, 80., k));
            ui.label(tr("Max extents"));
            ui.horizontal(|ui| {
                let mut unlimited = s.max_extents.eq_ignore_ascii_case("UNLIMITED");
                let k = color(&o.max_extents, &s.max_extents);
                if unlimited {
                    ui.add_enabled_ui(false, |ui| ui.add_sized([80., 20.], egui::TextEdit::singleline(&mut String::new())));
                } else {
                    ui.add_sized([80., 20.], field(&mut s.max_extents, 80., k));
                }
                if ui.checkbox(&mut unlimited, tr("Unlimited")).changed() {
                    s.max_extents = if unlimited { "UNLIMITED".into() } else { String::new() };
                }
            });
            ui.end_row();
            ui.label(tr("Percent increase"));
            let k = color(&o.pct_increase, &s.pct_increase);
            ui.add_sized([80., 20.], field(&mut s.pct_increase, 80., k));
            ui.end_row();
        });
        ui.add_space(6.);
        ui.weak(tr(if new_table {
            "Empty fields use the database defaults."
        } else {
            "Empty fields are left as they are. Changing the tablespace, initial extent or min extents moves the table \
             (ALTER TABLE ... MOVE ... UPDATE INDEXES)."
        }));
    });
}

/// A drop-down over `options` (value, label); highlighted when `changed`.
fn choice(ui: &mut egui::Ui, id: &str, value: &mut String, options: &[(&str, &str)], changed: bool) {
    let label = options.iter().find(|o| o.0 == value.as_str()).map_or(value.as_str(), |o| tr(o.1)).to_string();
    let r = egui::ComboBox::from_id_salt(id).width(170.).selected_text(label).show_ui(ui, |ui| {
        for (v, l) in options { ui.selectable_value(value, v.to_string(), tr(l)); }
    });
    if changed { r.response.highlight(); }
}

/// A size as a number plus a unit drop-down (bytes, K, M, G), kept as text like `64K`.
fn size_field(ui: &mut egui::Ui, id: &str, value: &mut String, color: Option<Color32>) {
    let v = value.trim().to_uppercase();
    let (mut num, mut unit) = match v.chars().last() {
        Some(u @ ('K' | 'M' | 'G' | 'T')) => (v[..v.len() - 1].trim().to_string(), u.to_string()),
        _ => (v.clone(), if v.is_empty() { "K".to_string() } else { String::new() }),
    };
    ui.horizontal(|ui| {
        ui.add_sized([80., 20.], field(&mut num, 80., color).hint_text(tr("(default)")));
        egui::ComboBox::from_id_salt(id).width(50.).selected_text(if unit.is_empty() { tr("bytes") } else { unit.as_str() }).show_ui(ui, |ui| {
            for (u, l) in [("", "bytes"), ("K", "K"), ("M", "M"), ("G", "G")] { ui.selectable_value(&mut unit, u.to_string(), tr(l)); }
        });
    });
    *value = if num.trim().is_empty() { String::new() } else { format!("{}{unit}", num.trim()) };
}
