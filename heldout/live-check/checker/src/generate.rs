//! Applications, users, queries and commits from a seed.

#[path = "fixed.rs"]
mod fixed;

use crate::world::{Claims, Dir, Field, Filter, Page, Test, World};
use rand::{rngs::StdRng, seq::SliceRandom, Rng};
use serde_json::json;
use spec::{
    App, Cell, Column, Commit, Grant, Op, Operand, Policy, Rel, RelKind, Row, Table, Ty, Write,
};
use std::collections::{BTreeMap, BTreeSet};

/// How much a seed may make.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Size {
    /// One table, one policy.
    Tiny,
    Normal,
    /// More rows and commits, fewer kinds of them.
    Large,
    /// The published applications of `fixed.rs`.
    Slack,
    Todo,
}

/// What the values of a column are drawn from. Few values make conditions
/// meet rows; unique ones show where a cell went.
#[derive(Clone, Debug, PartialEq)]
enum Purpose {
    Key,
    /// The key of a user, who signs in by it.
    Person,
    /// A reference to the column of another table's key.
    Link(usize, String),
    Owner,
    Team,
    State,
    Level,
    Flag,
    Score,
    At,
    Note,
    Long,
    Blob,
    Doc,
    Big,
}

pub struct User {
    pub name: String,
    pub role: String,
    pub claims: Claims,
}

pub struct Generator {
    people: u32,
    /// Rows that were deleted, as they were.
    graves: Vec<(usize, Row)>,
    pub rng: StdRng,
    size: Size,
    purposes: BTreeMap<(usize, String), Purpose>,
    nonce: u32,
    /// What `x-email` holds in this application.
    third: Purpose,
    /// Whether teams are text in this application, or numbers.
    named_teams: bool,
    /// Only keys of text. An answer carries no revision of a row with a whole
    /// number in its key, which is a `BigInt` in GraphQL.
    pub text_keys: bool,
    /// For [`crate::wakes`]: more queries, more of them with an offset, and more
    /// rows to skip.
    pub searching: bool,
}

const WORDS: [&str; 12] = [
    "amber", "birch", "cedar", "delta", "ember", "fjord", "grove", "heath", "inlet", "jetty",
    "knoll", "lagoon",
];
const OWNERS: [&str; 5] = ["u1", "u2", "u3", "u4", "U1"];
/// Owners that are told apart by what a looser comparison overlooks: a space at
/// the end, and one letter in two encodings.
const LOOKALIKES: [&str; 3] = ["u1 ", "\u{fc}1", "u\u{308}1"];
/// Claims that are numbers, but not as the framework writes them. With the
/// protocol they are refused.
pub const ODD_NUMBERS: [&str; 3] = ["+2", "02", "+4"];
const STATES: [&str; 6] = ["open", "held", "done", "Open", "", "ope%"];
const TIMES: [&str; 9] = [
    "2024-03-01T10:00:00Z",
    "2024-03-01 10:00:00+00",
    "2024-03-01T12:00:00+02:00",
    "2024-03-01T10:00:00.5Z",
    "2024-02-29T23:59:59.999999Z",
    "2025-01-01T00:00:00Z",
    "2025-01-01 00:00:00.000+00",
    "1999-12-31T19:00:00-05:00",
    "2031-07-04T04:05:06.070000+00:00",
];
const SCORES: [f64; 10] = [
    -1.5,
    0.0,
    -0.0,
    2.0,
    0.1,
    0.30000000000000004,
    3.25,
    1e-7,
    1e15,
    -2.5e100,
];
const BIGS: [i64; 7] = [
    0,
    -1,
    (1 << 53) + 1,
    -(1 << 53) - 1,
    i64::MAX,
    i64::MIN + 1,
    1_000_000_007,
];

/// The mark of a unique value, and its shape: this prefix, six digits and `q`.
pub const MARK: &str = "zq9x";

impl Generator {
    pub fn new(rng: StdRng, size: Size) -> Self {
        Self {
            graves: Vec::new(),
            people: 0,
            rng,
            size,
            purposes: BTreeMap::new(),
            nonce: 0,
            third: Purpose::State,
            named_teams: false,
            text_keys: false,
            searching: false,
        }
    }

    fn chance(&mut self, p: f64) -> bool {
        self.rng.gen_bool(p)
    }

    fn pick<'a, T>(&mut self, from: &'a [T]) -> &'a T {
        from.choose(&mut self.rng).expect("a choice")
    }

    fn mark(&mut self) -> String {
        self.nonce += 1;
        format!("{MARK}{:06}q", self.nonce)
    }

    // ---- the application ------------------------------------------------

    pub fn app(&mut self, name: &str, issuer: &str, jwks: String, protocol: bool) -> App {
        self.named_teams = self.chance(0.25);
        let (tables, grants) = match self.size {
            Size::Tiny => (self.tiny(), Vec::new()),
            Size::Slack => self.slack(),
            Size::Todo => self.todo(),
            _ => (self.tables(), Vec::new()),
        };
        let roles: Vec<String> = match self.size {
            Size::Tiny => vec!["member".into()],
            Size::Slack | Size::Todo => vec!["user".into()],
            _ => ["member", "auditor", "guest"][..self.rng.gen_range(1..=3)]
                .iter()
                .map(|role| (*role).to_owned())
                .collect(),
        };
        self.third = self
            .pick(&[Purpose::State, Purpose::At, Purpose::Flag, Purpose::Score])
            .clone();
        let mut app = App {
            name: name.to_owned(),
            tables,
            roles,
            grants,
            issuer: issuer.to_owned(),
            audience: "live-check".into(),
            jwks,
            protocol_key: protocol.then(|| self.rng.gen()),
            projected: false,
        };
        if self.size == Size::Tiny {
            app.grants.push(Grant {
                role: "member".into(),
                table: 0,
                columns: None,
                rows: Some(Policy::Cmp(
                    "owner".into(),
                    Op::Eq,
                    Operand::Claim("x-user-id".into()),
                )),
                limit: None,
                aggregations: false,
            });
            return app;
        }
        if !app.grants.is_empty() {
            return app;
        }
        for role in app.roles.clone() {
            let mut granted = false;
            for table in 0..app.tables.len() {
                if !app.tables[table].exposed || (granted && self.chance(0.12)) {
                    continue;
                }
                granted = true;
                let grant = self.grant(&app, &role, table);
                app.grants.push(grant);
            }
        }
        app
    }

    fn column(&mut self, table: usize, name: &str, purpose: Purpose, nullable: bool) -> Column {
        let ty = match &purpose {
            Purpose::Key | Purpose::Person | Purpose::Link(..) => {
                unreachable!("typed by the key")
            }
            Purpose::Owner | Purpose::State | Purpose::Note | Purpose::Long => Ty::Text,
            // One claim is one kind of value for a role, so all teams are.
            Purpose::Team if self.named_teams => Ty::Text,
            Purpose::Team => *self.pick(&[Ty::Int, Ty::Uint]),
            Purpose::Level => *self.pick(&[Ty::Int, Ty::Uint]),
            Purpose::Flag => Ty::Bool,
            Purpose::Score => Ty::Float,
            Purpose::At => Ty::Time,
            Purpose::Blob => Ty::Bytes,
            Purpose::Doc => Ty::Json,
            Purpose::Big => Ty::Int,
        };
        self.purposes.insert((table, name.to_owned()), purpose);
        Column {
            name: name.to_owned(),
            ty,
            nullable,
        }
    }

    fn key_column(&mut self, table: usize, name: &str) -> Column {
        let ty = match self.rng.gen_range(0..10) {
            _ if self.text_keys => Ty::Text,
            0..=4 => Ty::Text,
            5..=7 => Ty::Int,
            _ => Ty::Uint,
        };
        self.purposes.insert((table, name.to_owned()), Purpose::Key);
        Column {
            name: name.to_owned(),
            ty,
            nullable: false,
        }
    }

    fn tiny(&mut self) -> Vec<Table> {
        let mut id = self.key_column(0, "id");
        id.ty = Ty::Text;
        let columns = vec![
            id,
            self.column(0, "owner", Purpose::Owner, false),
            self.column(0, "note", Purpose::Note, false),
        ];
        vec![Table {
            model: "Amber".into(),
            name: "amber".into(),
            columns,
            key: vec!["id".into()],
            indexes: Vec::new(),
            rels: Vec::new(),
            exposed: true,
        }]
    }

    fn tables(&mut self) -> Vec<Table> {
        let count = self.rng.gen_range(2..=5);
        let mut words = WORDS;
        words.shuffle(&mut self.rng);
        let mut tables: Vec<Table> = Vec::new();
        for (place, word) in words.iter().take(count).enumerate() {
            let mut columns = vec![self.key_column(place, "id")];
            let mut key = vec!["id".to_owned()];
            if self.chance(0.25) {
                columns.push(self.key_column(place, "part"));
                key.push("part".into());
                if self.chance(0.5) {
                    key.reverse();
                }
            }
            let optional = [
                ("owner", Purpose::Owner, 0.8),
                ("team", Purpose::Team, 0.6),
                ("state", Purpose::State, 0.6),
                ("level", Purpose::Level, 0.5),
                ("flag", Purpose::Flag, 0.5),
                ("score", Purpose::Score, 0.4),
                ("at", Purpose::At, 0.5),
                ("note", Purpose::Note, 0.9),
                ("long", Purpose::Long, 0.3),
                ("blob", Purpose::Blob, 0.3),
                ("doc", Purpose::Doc, 0.4),
                ("big", Purpose::Big, 0.3),
            ];
            for (name, purpose, chance) in optional {
                if self.chance(chance) {
                    let nullable = self.chance(0.4);
                    columns.push(self.column(place, name, purpose, nullable));
                }
            }
            tables.push(Table {
                model: word[..1].to_uppercase() + &word[1..],
                name: (*word).to_owned(),
                columns,
                key,
                indexes: Vec::new(),
                rels: Vec::new(),
                exposed: true,
            });
        }
        // Links from a child to a parent, each way in GraphQL or not.
        for child in 0..count {
            for parent in 0..count {
                let chance = if child == parent { 0.15 } else { 0.35 };
                if self.chance(chance) {
                    self.link(&mut tables, child, parent);
                }
            }
        }
        // Many-to-many through a table of its own.
        for _ in 0..self.rng.gen_range(0..=2) {
            let (left, right) = (self.rng.gen_range(0..count), self.rng.gen_range(0..count));
            if left != right && tables.len() < 9 {
                let word = words[count + tables.len() - count];
                self.join(&mut tables, left, right, word);
            }
        }
        for table in &mut tables {
            for column in table.columns.clone() {
                let indexable = !matches!(column.ty, Ty::Json | Ty::Bytes);
                // With an index a relationship in a policy is routed by row.
                let often = if self.searching { 0.9 } else { 0.3 };
                if indexable && !table.key.contains(&column.name) && self.chance(often) {
                    table.indexes.push(vec![column.name]);
                }
            }
        }
        tables
    }

    /// Columns in `child` that hold a key of `parent`.
    fn reference(&mut self, tables: &mut [Table], child: usize, parent: usize) -> Vec<String> {
        let nullable = self.chance(0.5);
        let prefix = tables[parent].name.clone();
        let mut names = Vec::new();
        for key in tables[parent].key.clone() {
            let name = format!("{prefix}_{key}");
            let ty = tables[parent].column(&key).ty;
            let purpose = Purpose::Link(parent, key);
            self.purposes.insert((child, name.clone()), purpose);
            tables[child].columns.push(Column {
                name: name.clone(),
                ty,
                nullable,
            });
            names.push(name);
        }
        names
    }

    fn link(&mut self, tables: &mut [Table], child: usize, parent: usize) {
        let keys = self.reference(tables, child, parent);
        let (child_name, parent_name) = (tables[child].name.clone(), tables[parent].name.clone());
        let both = self.chance(0.7);
        if both || self.chance(0.5) {
            tables[child].rels.push(Rel {
                field: format!("its_{parent_name}"),
                kind: RelKind::BelongsTo,
                target: parent,
                keys: keys.clone(),
                through: None,
                target_keys: Vec::new(),
            });
            if !both {
                return;
            }
        }
        tables[parent].rels.push(Rel {
            field: format!("all_{child_name}"),
            kind: RelKind::HasMany,
            target: child,
            keys,
            through: None,
            target_keys: Vec::new(),
        });
    }

    fn join(&mut self, tables: &mut Vec<Table>, left: usize, right: usize, word: &str) {
        let place = tables.len();
        tables.push(Table {
            model: word[..1].to_uppercase() + &word[1..],
            name: word.to_owned(),
            columns: Vec::new(),
            key: Vec::new(),
            indexes: Vec::new(),
            rels: Vec::new(),
            exposed: self.rng.gen_bool(0.3),
        });
        let lefts = self.reference(tables, place, left);
        let rights = self.reference(tables, place, right);
        for column in &mut tables[place].columns {
            column.nullable = false;
        }
        tables[place].key = lefts.iter().chain(&rights).cloned().collect();
        if self.chance(0.5) {
            let note = self.column(place, "note", Purpose::Note, false);
            tables[place].columns.push(note);
        }
        for (from, to, keys, others) in [
            (left, right, &lefts, &rights),
            (right, left, &rights, &lefts),
        ] {
            if self.rng.gen_bool(0.8) {
                let field = format!("{}_by_{word}", tables[to].name);
                tables[from].rels.push(Rel {
                    field,
                    kind: RelKind::ManyToMany,
                    target: to,
                    keys: keys.clone(),
                    through: Some(place),
                    target_keys: others.clone(),
                });
            }
        }
    }

    // ---- permissions ----------------------------------------------------

    fn grant(&mut self, app: &App, role: &str, table: usize) -> Grant {
        let of = &app.tables[table];
        let columns = if self.chance(0.4) {
            None
        } else {
            let mut names: Vec<String> = Vec::new();
            for column in &of.columns {
                let chance = if of.key.contains(&column.name) {
                    0.85
                } else {
                    0.7
                };
                if self.chance(chance) {
                    names.push(column.name.clone());
                }
            }
            if names.is_empty() {
                names.push(of.columns[0].name.clone());
            }
            Some(names)
        };
        let rows = self.chance(0.88).then(|| self.policy(app, table, 2));
        Grant {
            role: role.to_owned(),
            table,
            columns,
            rows,
            limit: self.chance(0.2).then(|| self.rng.gen_range(1..8)),
            aggregations: self.chance(0.6),
        }
    }

    fn policy(&mut self, app: &App, table: usize, depth: u32) -> Policy {
        if depth > 0 && self.chance(0.45) {
            let items = self.rng.gen_range(1..=3);
            let items = (0..items)
                .map(|_| self.policy(app, table, depth - 1))
                .collect();
            return match self.rng.gen_range(0..5) {
                0 | 1 => Policy::And(items),
                2 | 3 => Policy::Or(items),
                _ => Policy::Not(Box::new(Policy::Or(items))),
            };
        }
        let of = &app.tables[table];
        if depth > 0 && !of.rels.is_empty() && self.chance(0.3) {
            let rel = self.pick(&of.rels).clone();
            let predicate = self.policy(app, rel.target, depth - 1);
            return Policy::Rel(rel.field, Box::new(predicate));
        }
        for _ in 0..8 {
            let column = self.pick(&of.columns).clone();
            let purpose = self.purposes[&(table, column.name.clone())].clone();
            if let Some(policy) = self.leaf(&column, &purpose) {
                return policy;
            }
        }
        Policy::And(Vec::new())
    }

    fn leaf(&mut self, column: &Column, purpose: &Purpose) -> Option<Policy> {
        let name = column.name.clone();
        if column.nullable && self.chance(0.15) {
            return Some(Policy::IsNull(name, self.chance(0.5)));
        }
        let claim = self.claim_for(column, purpose);
        let order = [Op::Eq, Op::Neq, Op::Gt, Op::Gte, Op::Lt, Op::Lte];
        match purpose {
            Purpose::Owner | Purpose::Team => {
                let claim = Operand::Claim(claim?);
                Some(match self.rng.gen_range(0..8) {
                    0 if column.ty == Ty::Text => Policy::Cmp(name, *self.pick(&order), claim),
                    0 => Policy::Cmp(name, Op::Neq, claim),
                    1 => {
                        let mut values = vec![claim];
                        values.push(Operand::Lit(self.cell(column, purpose)));
                        values.retain(|value| *value != Operand::Lit(Cell::Null));
                        Policy::In {
                            column: name,
                            values,
                            negated: self.chance(0.25),
                        }
                    }
                    _ => Policy::Cmp(name, Op::Eq, claim),
                })
            }
            Purpose::State if self.chance(0.2) => {
                let pattern = self
                    .pick(&["op%", "%e%", "_pen", "%", "ope\\%"])
                    .to_string();
                let op = *self.pick(&[Op::Like, Op::Ilike]);
                Some(Policy::Cmp(name, op, Operand::Lit(Cell::Text(pattern))))
            }
            Purpose::State if self.chance(0.4) => {
                let count = self.rng.gen_range(0..3);
                let values = (0..count).map(|_| Cell::Text(self.pick(&STATES).to_string()));
                Some(Policy::In {
                    column: name,
                    values: values.map(Operand::Lit).collect::<Vec<_>>(),
                    negated: self.chance(0.3),
                })
            }
            Purpose::Long => {
                let op = *self.pick(&[Op::Neq, Op::Gt, Op::Lte]);
                let middle = Cell::Text(format!("{MARK}0003"));
                Some(Policy::Cmp(name, op, Operand::Lit(middle)))
            }
            Purpose::Big => {
                let op = *self.pick(&order);
                let value = self.value(column, purpose);
                Some(Policy::Cmp(name, op, Operand::Lit(value)))
            }
            Purpose::State | Purpose::Flag => {
                let op = match purpose {
                    Purpose::State if self.chance(0.3) => *self.pick(&order),
                    _ => *self.pick(&[Op::Eq, Op::Eq, Op::Neq]),
                };
                let rhs = self.operand(column, purpose, claim);
                Some(Policy::Cmp(name, op, rhs))
            }
            Purpose::Level | Purpose::Score | Purpose::At => {
                let op = *self.pick(&order);
                let rhs = self.operand(column, purpose, claim);
                Some(Policy::Cmp(name, op, rhs))
            }
            _ => None,
        }
    }

    fn operand(&mut self, column: &Column, purpose: &Purpose, claim: Option<String>) -> Operand {
        match claim {
            Some(claim) if self.chance(0.6) => Operand::Claim(claim),
            _ => Operand::Lit(self.value(column, purpose)),
        }
    }

    /// The claim whose values are those of this column.
    fn claim_for(&self, column: &Column, purpose: &Purpose) -> Option<String> {
        match purpose {
            Purpose::Owner => Some("x-user-id".into()),
            Purpose::Level if self.named_teams => None,
            Purpose::Team | Purpose::Level => Some("x-org-id".into()),
            other if *other == self.third && column.ty != Ty::Json => Some("x-email".into()),
            _ => None,
        }
    }

    pub fn users(&mut self, app: &App) -> Vec<User> {
        let mut users = Vec::new();
        let per_role = if self.size == Size::Tiny {
            2
        } else {
            6 / app.roles.len()
        };
        for role in &app.roles {
            for _ in 0..per_role {
                let mut claims = Claims::new();
                let owner = if self.size == Size::Tiny {
                    OWNERS[users.len()]
                } else if self.chance(0.1) {
                    "nobody"
                } else {
                    *self.pick(&OWNERS)
                };
                let owner = self.lookalike(owner);
                claims.insert("x-user-id".into(), owner);
                if !self.chance(0.04) {
                    let mut team = self.rng.gen_range(1..=4).to_string();
                    if self.chance(0.05) {
                        team = self.pick(&ODD_NUMBERS).to_string();
                    } else if self.chance(0.05) {
                        team = "-3".into();
                    }
                    claims.insert("x-org-id".into(), team);
                }
                if !self.chance(0.04) {
                    let value = match &self.third {
                        Purpose::State => self.pick(&STATES[..4]).to_string(),
                        Purpose::At => self.pick(&TIMES).to_string(),
                        Purpose::Flag => self.pick(&["true", "false"]).to_string(),
                        _ => self.pick(&SCORES).to_string(),
                    };
                    claims.insert("x-email".into(), value);
                }
                users.push(User {
                    name: format!("{role}{}", users.len()),
                    role: role.clone(),
                    claims,
                });
            }
        }
        users
    }

    // ---- values ----------------------------------------------------------

    /// `owner`, or sometimes one that is nearly another, or a long one, which
    /// the framework does not repeat in its feed of changes.
    fn lookalike(&mut self, owner: &str) -> String {
        match self.rng.gen_range(0..40) {
            _ if self.size == Size::Tiny => owner.to_owned(),
            0..=3 => self.pick(&LOOKALIKES).to_string(),
            4 => "long".repeat(300),
            _ => owner.to_owned(),
        }
    }

    /// A value of this column's purpose, never null.
    fn value(&mut self, column: &Column, purpose: &Purpose) -> Cell {
        match purpose {
            Purpose::Key | Purpose::Person | Purpose::Link(..) => {
                unreachable!("keys are made with their rows")
            }
            Purpose::Owner => {
                let owner = *self.pick(&OWNERS);
                Cell::Text(self.lookalike(owner))
            }
            Purpose::State => Cell::Text(self.pick(&STATES).to_string()),
            Purpose::Team | Purpose::Level => {
                let value = self.rng.gen_range(1..=4);
                match column.ty {
                    Ty::Text => Cell::Text(value.to_string()),
                    Ty::Uint => Cell::Uint(value),
                    _ => Cell::Int(value as i64),
                }
            }
            Purpose::Flag => Cell::Bool(self.chance(0.5)),
            Purpose::Score => Cell::Float(*self.pick(&SCORES)),
            Purpose::At => Cell::Time(self.pick(&TIMES).to_string()),
            Purpose::Note => Cell::Text(format!("n {}", self.mark())),
            Purpose::Long => {
                let length = *self.pick(&[10, 900, 1100, 5000]);
                Cell::Text(format!("{} {}", self.mark(), "ab ü".repeat(length / 5)))
            }
            Purpose::Blob => {
                let length = *self.pick(&[0, 3, 7, 16, 57, 58, 130]);
                Cell::Bytes((0..length).map(|_| self.rng.gen()).collect())
            }
            Purpose::Doc => {
                let mark = self.mark();
                Cell::Json(match self.rng.gen_range(0..6) {
                    0 => json!([mark, 1, null, { "a": [] }]),
                    1 => json!(mark),
                    2 => json!({ "mark": mark, "n": 1.5, "deep": { "x": [1, 2, { "y": false }] } }),
                    3 => json!({ "mark": mark, "items": [1, 2, 3], "value": { "records": [] } }),
                    // Also in a required column, where GraphQL has no value for it.
                    4 => self.pick(&[json!(7), json!(7.5), json!(null)]).clone(),
                    _ => json!({ "mark": mark }),
                })
            }
            Purpose::Big => Cell::Int(*self.pick(&BIGS)),
        }
    }

    fn cell(&mut self, column: &Column, purpose: &Purpose) -> Cell {
        if column.nullable && self.chance(0.2) {
            return Cell::Null;
        }
        self.value(column, purpose)
    }

    fn key_cell(&mut self, ty: Ty) -> Cell {
        self.nonce += 1;
        match ty {
            Ty::Text => Cell::Text(format!("{MARK}{:06}q", self.nonce)),
            Ty::Uint => Cell::Uint(u64::from(self.nonce)),
            _ => Cell::Int(i64::from(self.nonce) - 20),
        }
    }

    /// A new row of `table` whose links lead to rows of `world`, mostly.
    /// `None` when it needs a parent that does not exist.
    pub fn row(&mut self, world: &World, table: usize) -> Option<Row> {
        let of = world.app.tables[table].clone();
        let mut row = Row::new();
        for column in &of.columns {
            let purpose = self.purposes[&(table, column.name.clone())].clone();
            let cell = match purpose {
                Purpose::Key => self.key_cell(column.ty),
                Purpose::Person => {
                    self.people += 1;
                    Cell::Text(format!("u{}", self.people))
                }
                Purpose::Link(..) => continue,
                purpose => self.cell(column, &purpose),
            };
            row.insert(column.name.clone(), cell);
        }
        for (names, parent) in self.links(table, &of) {
            let cells = self.link_cells(world, &of, &names, parent, &row)?;
            row.extend(names.iter().cloned().zip(cells));
        }
        let key = world.key(table, &row);
        (!world.tables[table].contains_key(&key)).then_some(row)
    }

    /// The groups of columns of `table` that name a row of another table.
    fn links(&self, table: usize, of: &Table) -> Vec<(Vec<String>, usize)> {
        let mut groups: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for column in &of.columns {
            if let Purpose::Link(parent, _) = &self.purposes[&(table, column.name.clone())] {
                groups.entry(*parent).or_default().push(column.name.clone());
            }
        }
        groups.into_iter().map(|(at, names)| (names, at)).collect()
    }

    fn link_cells(
        &mut self,
        world: &World,
        of: &Table,
        names: &[String],
        parent: usize,
        _row: &Row,
    ) -> Option<Vec<Cell>> {
        let nullable = names.iter().all(|name| of.column(name).nullable);
        if nullable && self.chance(0.2) {
            return Some(vec![Cell::Null; names.len()]);
        }
        let keys = &world.app.tables[parent].key;
        // A link may dangle: nothing declares a foreign key.
        if !of.key.contains(&names[0]) && self.chance(0.08) {
            return Some(
                keys.iter()
                    .map(|key| match world.app.tables[parent].column(key).ty {
                        Ty::Text => Cell::Text("nowhere".into()),
                        Ty::Uint => Cell::Uint(999_999),
                        _ => Cell::Int(-999_999),
                    })
                    .collect(),
            );
        }
        let parents: Vec<&Row> = world.tables[parent].values().collect();
        let parent = parents.choose(&mut self.rng);
        match parent {
            Some(parent) => Some(keys.iter().map(|key| parent[key].clone()).collect()),
            None if nullable => Some(vec![Cell::Null; names.len()]),
            None => None,
        }
    }

    // ---- queries -----------------------------------------------------------

    pub fn queries(&mut self, world: &World, role: &str) -> Vec<Page> {
        let app = world.app.clone();
        if self.size == Size::Tiny {
            return vec![Page {
                table: 0,
                filter: None,
                order: Vec::new(),
                limit: None,
                offset: None,
                fields: vec![
                    Field::Column("id".into(), "id".into()),
                    Field::Column("note".into(), "note".into()),
                ],
            }];
        }
        match self.size {
            Size::Slack => return fixed::slack_queries(),
            Size::Todo => return fixed::todo_queries(),
            _ => {}
        }
        let granted: Vec<usize> = (0..app.tables.len())
            .filter(|table| app.grant(role, *table).is_some())
            .collect();
        (0..if self.searching { 10 } else { 4 })
            .map(|_| {
                let table = *self.pick(&granted);
                self.page(world, role, table, 3, true)
            })
            .collect()
    }

    fn columns(&self, app: &App, role: &str, table: usize) -> Vec<Column> {
        let grant = app.grant(role, table).expect("granted");
        let columns = app.tables[table].columns.iter();
        columns
            .filter(|column| match &grant.columns {
                None => true,
                Some(columns) => columns.contains(&column.name),
            })
            .cloned()
            .collect()
    }

    fn page(&mut self, world: &World, role: &str, table: usize, depth: u32, root: bool) -> Page {
        let app = world.app.clone();
        let columns = self.columns(&app, role, table);
        let filter = self.chance(0.5).then(|| self.filter(world, role, table, 2));
        let mut order = Vec::new();
        if self.chance(0.5) {
            for _ in 0..self.rng.gen_range(1..=2) {
                let column = self.pick(&columns).clone();
                if column.ty == Ty::Json || order.iter().any(|(name, _)| *name == column.name) {
                    continue;
                }
                let dir = Dir {
                    descending: self.chance(0.5),
                    nulls_first: self.chance(0.3).then(|| self.chance(0.5)),
                };
                order.push((column.name, dir));
            }
        }
        let limit = self.chance(0.45).then(|| self.rng.gen_range(0..8));
        let offset = self
            .chance(match (root, self.searching) {
                (true, true) => 0.4,
                (true, false) => 0.15,
                (false, _) => 0.08,
            })
            .then(|| self.rng.gen_range(0..4));
        Page {
            table,
            filter,
            order,
            limit,
            offset,
            fields: self.fields(world, role, table, depth),
        }
    }

    fn fields(&mut self, world: &World, role: &str, table: usize, depth: u32) -> Vec<Field> {
        let app = world.app.clone();
        let columns = self.columns(&app, role, table);
        let mut fields = Vec::new();
        for column in &columns {
            if self.chance(0.6) {
                let alias = match self.chance(0.1) {
                    true => format!("as_{}", column.name),
                    false => column.name.clone(),
                };
                fields.push(Field::Column(alias, column.name.clone()));
            }
        }
        if self.chance(0.1) {
            fields.push(Field::Typename);
        }
        if depth > 1 {
            for rel in &app.tables[table].rels {
                let Some(target) = app.grant(role, rel.target) else {
                    continue;
                };
                let list = rel.kind != RelKind::BelongsTo;
                if list && target.aggregations && self.chance(0.3) {
                    let filter = self
                        .chance(0.5)
                        .then(|| self.filter(world, role, rel.target, 1));
                    let nodes = self
                        .chance(0.4)
                        .then(|| self.fields(world, role, rel.target, depth - 1));
                    fields.push(Field::Aggregate {
                        alias: format!("{}_aggregate", rel.field),
                        rel: rel.field.clone(),
                        filter,
                        count: nodes.is_none() || self.chance(0.6),
                        nodes,
                    });
                }
                if self.chance(0.5) {
                    let alias = rel.field.clone();
                    fields.push(if list {
                        let page = self.page(world, role, rel.target, depth - 1, false);
                        Field::Many(alias.clone(), alias, page)
                    } else {
                        let inner = self.fields(world, role, rel.target, depth - 1);
                        Field::One(alias.clone(), alias, inner)
                    });
                }
            }
        }
        if fields.is_empty() {
            let name = self.pick(&columns).name.clone();
            fields.push(Field::Column(name.clone(), name));
        }
        fields
    }

    fn filter(&mut self, world: &World, role: &str, table: usize, depth: u32) -> Filter {
        let app = world.app.clone();
        if depth > 0 && self.chance(0.4) {
            let count = self.rng.gen_range(0..=3);
            let items = (0..count)
                .map(|_| self.filter(world, role, table, depth - 1))
                .collect();
            return match self.rng.gen_range(0..5) {
                0 | 1 => Filter::And(items),
                2 | 3 => Filter::Or(items),
                _ => Filter::Not(Box::new(Filter::And(items))),
            };
        }
        let rels: Vec<&Rel> = app.tables[table]
            .rels
            .iter()
            .filter(|rel| app.grant(role, rel.target).is_some())
            .collect();
        if depth > 0 && !rels.is_empty() && self.chance(0.3) {
            let rel = (*self.pick(&rels)).clone();
            let item = self.filter(world, role, rel.target, depth - 1);
            return Filter::Rel(rel.field, Box::new(item));
        }
        let columns = self.columns(&app, role, table);
        let column = self.pick(&columns).clone();
        if column.nullable && self.chance(0.2) {
            return Filter::IsNull(column.name, self.chance(0.5));
        }
        let purpose = self.purposes[&(table, column.name.clone())].clone();
        let value = match &purpose {
            Purpose::Doc | Purpose::Blob => {
                return match column.nullable {
                    true => Filter::IsNull(column.name, self.chance(0.5)),
                    false => Filter::All,
                }
            }
            // A value that some row has, seen by this user or not.
            Purpose::Key | Purpose::Link(..) | Purpose::Note | Purpose::Long => {
                let rows: Vec<&Row> = world.tables[table].values().collect();
                match rows.choose(&mut self.rng) {
                    Some(row) => row[&column.name].clone(),
                    None => return Filter::All,
                }
            }
            purpose => self.value(&column, purpose),
        };
        if self.chance(0.03) {
            return Filter::Column(column.name, Test::Is(Op::Eq), Cell::Null);
        }
        if matches!(value, Cell::Null) {
            return Filter::IsNull(column.name, true);
        }
        if let (Cell::Text(text), true) = (&value, self.chance(0.3)) {
            let (test, pattern) = match self.rng.gen_range(0..4) {
                0 => (Test::Icontains, text.chars().take(3).collect::<String>()),
                1 => (Test::Is(Op::Ilike), "%E%".to_owned()),
                2 => (Test::Is(Op::Like), "%e%".to_owned()),
                _ => (Test::Is(Op::Like), "_p%".to_owned()),
            };
            return Filter::Column(column.name, test, Cell::Text(pattern));
        }
        if self.chance(0.2) {
            let more = self.rng.gen_range(0..3);
            let mut values = vec![value];
            for _ in 0..more {
                if !matches!(
                    purpose,
                    Purpose::Key | Purpose::Link(..) | Purpose::Note | Purpose::Long
                ) {
                    values.push(self.value(&column, &purpose));
                }
            }
            return Filter::In(column.name, self.chance(0.3), values);
        }
        let op = match purpose {
            Purpose::Owner | Purpose::Team | Purpose::State | Purpose::Flag
                if purpose == Purpose::Flag || self.chance(0.8) =>
            {
                *self.pick(&[Op::Eq, Op::Eq, Op::Neq])
            }
            _ => *self.pick(&[Op::Eq, Op::Neq, Op::Gt, Op::Gte, Op::Lt, Op::Lte]),
        };
        Filter::Column(column.name, Test::Is(op), value)
    }

    // ---- commits -------------------------------------------------------------

    /// The rows an application starts with.
    pub fn first(&mut self, world: &mut World) -> Commit {
        let rows = match self.size {
            Size::Tiny => 6,
            Size::Normal if self.searching => *self.pick(&[6, 15, 30]),
            Size::Normal => *self.pick(&[0, 8, 20]),
            Size::Large => 150,
            Size::Slack | Size::Todo => 12,
        };
        let mut writes = Vec::new();
        for table in 0..world.app.tables.len() {
            for _ in 0..rows {
                if let Some(row) = self.row(world, table) {
                    let write = Write::Insert { table, row };
                    world.apply(&Commit {
                        writes: vec![write.clone()],
                    });
                    writes.push(write);
                }
            }
        }
        Commit { writes }
    }

    pub fn commit(&mut self, world: &World) -> Commit {
        let count = match self.rng.gen_range(0..10) {
            0..=5 => 1,
            6..=8 => self.rng.gen_range(2..6),
            _ => self.rng.gen_range(20..60),
        };
        // Each write sees the ones before it, and no row is written twice: the
        // framework orders the writes of a commit itself.
        let mut after = world.clone();
        let mut written = BTreeSet::new();
        let mut writes = Vec::new();
        for _ in 0..count {
            if let Some(write) = self.write(&after, &written) {
                let single = Commit {
                    writes: vec![write.clone()],
                };
                written.extend(after.apply(&single));
                writes.push(write);
            }
        }
        Commit { writes }
    }

    fn write(&mut self, world: &World, written: &BTreeSet<(usize, String)>) -> Option<Write> {
        let table = self.rng.gen_range(0..world.app.tables.len());
        let of = world.app.tables[table].clone();
        let free: Vec<&String> = world.tables[table]
            .keys()
            .filter(|key| !written.contains(&(table, (*key).clone())))
            .collect();
        let existing = free.choose(&mut self.rng).map(|key| (*key).clone());
        let Some(existing) = existing.filter(|_| !self.chance(0.25)) else {
            // A row that was deleted may come back.
            let back = self.graves.iter().position(|(at, _)| *at == table);
            let row = match back.filter(|_| self.chance(0.4)) {
                Some(grave) => self.graves.swap_remove(grave).1,
                None => self.row(world, table)?,
            };
            let key = world.key(table, &row);
            if world.tables[table].contains_key(&key) {
                return None;
            }
            if written.contains(&(table, key)) {
                return None;
            }
            return Some(match self.chance(0.5) {
                true => Write::Insert { table, row },
                false => Write::Put { table, row },
            });
        };
        let row = world.tables[table][&existing].clone();
        let key: Row = of
            .key
            .iter()
            .map(|name| (name.clone(), row[name].clone()))
            .collect();
        if self.chance(0.2) {
            self.graves.push((table, row));
            return Some(Write::Delete { table, key });
        }
        // Change one thing or some, or write the row as it was.
        let mut set = Row::new();
        let changes = *self.pick(&[0, 1, 1, 1, 1, 2, 3]);
        let links = self.links(table, &of);
        for _ in 0..changes {
            let column = self.pick(&of.columns).clone();
            if of.key.contains(&column.name) {
                continue;
            }
            let purpose = self.purposes[&(table, column.name.clone())].clone();
            if let Purpose::Link(parent, _) = purpose {
                let names = links.iter().find(|(_, at)| *at == parent);
                let names = names.expect("its group").0.clone();
                let cells = self.link_cells(world, &of, &names, parent, &row)?;
                set.extend(names.into_iter().zip(cells));
            } else {
                let cell = self.cell(&column, &purpose);
                set.insert(column.name, cell);
            }
        }
        if set.is_empty() || self.chance(0.4) {
            let mut row = row;
            row.extend(set);
            return Some(Write::Put { table, row });
        }
        Some(Write::Patch { table, key, set })
    }
}
