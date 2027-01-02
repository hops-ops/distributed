//! Which commits make a live read execute? The application counts the statements
//! that the framework has the database execute (`SUBJECT_STATEMENTS`), so this
//! needs no clock: a read that was woken and sent nothing is seen as well.
//!
//! One user of each role opens the queries of a generated application. After each
//! commit every read that executed is held against what
//! docs/live-query-delivery.md says wakes one. The reasons are found here from the
//! application, the rows and the query alone, by the words of that page:
//!
//! - `seen`: a written row that the user may see, before the commit or after;
//! - `database`: a row that its policy denies, but by a comparison that is left to
//!   the database (`like`, timestamps whose text is ordered otherwise, a text above
//!   1,024 bytes from another process, a JSON `null` that is tested for null);
//! - `no index`: a table that a relationship condition reads without an index;
//! - `absent`: a policy or `where` that asks that a related row is not there;
//! - `leads on`: a row of a table that a relationship condition or a join reads,
//!   which names the user or something they see.
//!
//! A read that executed for none of these is a finding: its user can then learn
//! of a row which the page calls closed.

use crate::client::{Connection, Failure};
use crate::generate::{Generator, User};
use crate::query::document;
use crate::run::Options;
use crate::system::{database, drop_database, fresh, Issuer, Process, ISSUER};
use crate::world::{instant, Claims, Field, Filter, Page, Test, Viewer, World};
use rand::{rngs::StdRng, Rng, SeedableRng};
use serde_json::{json, Value};
use spec::{App, Cell, Op, Operand, Policy, Rel, Reply, Row, Table, Ty};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

#[derive(Default, serde::Serialize)]
pub struct Counts {
    pub reads: u64,
    pub commits: u64,
    /// Of each pair of a commit and a read: why the read may execute, and of
    /// those how many did. `closed` is for no reason at all, and `aside` the same
    /// for a commit that wrote no table that the query names.
    pub pairs: BTreeMap<String, [u64; 2]>,
    /// Rows written in the closed pairs.
    pub closed_rows: u64,
    pub unknown_statements: u64,
}

struct Watched {
    role: String,
    user: usize,
    page: Page,
    text: String,
    statements: BTreeSet<String>,
}

pub async fn run(options: &Options) -> Result<(Counts, Vec<Value>), Failure> {
    let _ = std::fs::remove_dir_all(&options.folder);
    std::fs::create_dir_all(&options.folder)?;
    let name = format!("w{}", options.seed);
    let done = drive(options, &name).await;
    drop_database(options.dialect, &options.container, &name).await;
    done
}

async fn drive(options: &Options, name: &str) -> Result<(Counts, Vec<Value>), Failure> {
    let folder = &options.folder;
    let mut make = Generator::new(StdRng::seed_from_u64(options.seed), options.size);
    make.searching = true;
    let issuer = Issuer::new()?;
    make.text_keys = options.projected && options.seed % 4 != 0;
    let mut app = make.app("livewakes", ISSUER, issuer.jwks.clone(), true);
    app.projected = options.projected;
    let app = Arc::new(app);
    let users = make.users(&app);
    let file = folder.join("app.json");
    std::fs::write(&file, serde_json::to_vec_pretty(&*app)?)?;
    let file = file.display().to_string();
    let mut world = World::new(app.clone(), options.dialect);
    let first = make.first(&mut world);
    let url = database(options.dialect, &options.container, folder, name).await?;
    let args = ["origin", &file, &url, "127.0.0.1:0"];
    let mut origin = Process::start(&options.new, &args, &folder.join("new.log")).await?;
    let args = ["writer", &file, &url];
    let mut writer = Process::start(&options.new, &args, &folder.join("writer.log")).await?;
    if !first.writes.is_empty() {
        origin.commit(&first).await?;
    }

    let http = reqwest::Client::new();
    let (sender, mut arrivals) = mpsc::unbounded_channel();
    let mut connections = Vec::new();
    let mut watched: Vec<Watched> = Vec::new();
    for role in &app.roles {
        let able = |user: &User| {
            user.role == *role && !Viewer::new(&world, role, &user.claims).lacks_a_claim()
        };
        let Some(user) = users.iter().position(able) else {
            continue;
        };
        let token = issuer.token(&users[user])?;
        let connection = Connection::open(&origin.address, &token, sender.clone()).await?;
        for page in make.queries(&world, role) {
            let text = document(&app, &page);
            let answer = fresh(&http, &origin.address, &token, &text.query, &text.variables);
            if answer.await?.get("errors").is_some() {
                continue;
            }
            settled(&mut origin, Duration::from_millis(120)).await?;
            let id = watched.len();
            connection.subscribe(id, &text.subscription, &text.variables, false);
            let frame = tokio::time::timeout(Duration::from_secs(30), arrivals.recv()).await?;
            let frame = frame.ok_or("the connection ended")?;
            if frame.kind != "next" {
                return Err(format!("no first frame: {}", frame.text).into());
            }
            let statements = settled(&mut origin, Duration::from_millis(120)).await?;
            watched.push(Watched {
                role: role.clone(),
                user,
                page,
                text: text.subscription,
                statements: statements.into_iter().collect(),
            });
        }
        connections.push(connection);
    }

    let mut counts = Counts {
        reads: watched.len() as u64,
        ..Counts::default()
    };
    let mut findings = Vec::new();
    // What the last commit gave reasons for, and did not execute in its time.
    let mut owed = vec![String::new(); watched.len()];
    for number in 0..options.commits {
        let commit = make.commit(&world);
        if commit.writes.is_empty() {
            continue;
        }
        let before = world.clone();
        let touched = world.apply(&commit);
        counts.commits += 1;
        let other = make.rng.gen_bool(0.3);
        let process = if other { &mut writer } else { &mut origin };
        process.commit(&commit).await?;
        // The follower looks each 25 ms, and a tick comes each 102 ms.
        tokio::time::sleep(Duration::from_millis(110)).await;
        // An execution that comes later still is put down to the next commit.
        let executed = settled(&mut origin, options.quiet).await?;
        let known = |statement: &&String| {
            let mut all = watched.iter();
            all.any(|read| read.statements.contains(*statement))
        };
        counts.unknown_statements += executed.iter().filter(|s| !known(s)).count() as u64;
        for (read, owed) in watched.iter().zip(&mut owed) {
            let claims = &users[read.user].claims;
            let why = Reader {
                app: &app,
                role: &read.role,
                claims,
                other,
            };
            let why = why.reasons(&before, &world, &touched, &read.page);
            let ran = executed.iter().any(|one| read.statements.contains(one));
            // Reads with one SQL text are not told apart.
            let alone = watched
                .iter()
                .filter(|other| !other.statements.is_disjoint(&read.statements))
                .count()
                == 1;
            let reason = match (&why, alone) {
                (_, false) => "same text".to_owned(),
                (Ok(why), _) if why.is_empty() => {
                    counts.closed_rows += touched.len() as u64;
                    "closed".to_owned()
                }
                (Ok(why), _) => why.iter().copied().collect::<Vec<_>>().join(" + "),
                (Err(()), _) => "aside".to_owned(),
            };
            let due = match (ran, reason.as_str()) {
                (true, _) | (_, "closed" | "aside" | "same text") => String::new(),
                _ if other => format!("{reason}, by the other process"),
                _ => reason.clone(),
            };
            let owed = std::mem::replace(owed, due);
            let count = counts.pairs.entry(reason.clone()).or_default();
            count[0] += 1;
            count[1] += u64::from(ran);
            if ran && (reason == "closed" || reason == "aside") {
                let finding = json!({ "seed": options.seed, "commit": number, "other": other,
                    "reason": reason, "owed": owed, "claims": claims, "role": read.role,
                    "query": read.text, "writes": commit.writes, "before": rows(&before, &touched),
                    "executed": executed });
                println!(
                    "FINDING seed={} commit={number} {reason} (owed for the last commit: {owed}) {}: {}",
                    options.seed,
                    read.role,
                    short(&json!(read.text))
                );
                findings.push(finding);
            }
        }
        // What came is not judged here: the comparison does that.
        while let Ok(arrival) = arrivals.try_recv() {
            if arrival.kind != "next" {
                return Err(format!("a live read ended: {}", arrival.text).into());
            }
        }
    }
    if !findings.is_empty() {
        let file = folder.join("wakes.json");
        std::fs::write(file, serde_json::to_vec_pretty(&findings)?)?;
    }
    Ok((counts, findings))
}

fn rows(world: &World, touched: &BTreeSet<(usize, String)>) -> Value {
    let rows = touched
        .iter()
        .map(|(table, key)| json!([world.app.tables[*table].name, world.tables[*table].get(key)]));
    rows.collect()
}

fn short(value: &Value) -> String {
    value.to_string().chars().take(160).collect()
}

/// The live statements that ended since the last call, once none did for `quiet`.
async fn settled(origin: &mut Process, quiet: Duration) -> Result<Vec<String>, Failure> {
    let mut all = Vec::new();
    let mut last = Instant::now();
    while last.elapsed() < quiet {
        let Reply::Ready(statements) = origin.ask("?".into()).await? else {
            return Err("no statements".into());
        };
        let statements: Vec<String> = serde_json::from_str(&statements)?;
        let live = statements.into_iter().filter(|one| is_live(one));
        let before = all.len();
        all.extend(live);
        if all.len() > before {
            last = Instant::now();
        }
        tokio::time::sleep(Duration::from_millis(30)).await;
    }
    Ok(all)
}

/// Reads of the application's tables, and not what follows the change feed or
/// writes a row.
pub fn is_live(statement: &str) -> bool {
    let first = statement.split(' ').next().unwrap_or_default();
    let reads = first.eq_ignore_ascii_case("SELECT") || first.eq_ignore_ascii_case("WITH");
    reads
        && !statement.contains("distributed_read_model_changes")
        && !statement.contains("gateway_")
        && statement.to_ascii_lowercase().contains("json")
}

/// The truth of a condition as far as a written row alone says it: the least and
/// the greatest it may be. `Null` is SQL's own unknown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Truth {
    False,
    Null,
    True,
}

type Range = [Truth; 2];

const OPEN: Range = [Truth::False, Truth::True];

fn known(truth: Option<bool>) -> Range {
    [match truth {
        Some(true) => Truth::True,
        Some(false) => Truth::False,
        None => Truth::Null,
    }; 2]
}

fn not([least, greatest]: Range) -> Range {
    let not = |truth| match truth {
        Truth::True => Truth::False,
        Truth::Null => Truth::Null,
        Truth::False => Truth::True,
    };
    [not(greatest), not(least)]
}

fn all(items: impl Iterator<Item = Range>) -> Range {
    items.fold([Truth::True; 2], |a, b| [a[0].min(b[0]), a[1].min(b[1])])
}

fn any(items: impl Iterator<Item = Range>) -> Range {
    items.fold([Truth::False; 2], |a, b| [a[0].max(b[0]), a[1].max(b[1])])
}

struct Reader<'a> {
    app: &'a App,
    role: &'a str,
    claims: &'a Claims,
    /// Whether another process committed: it says no text above 1,024 bytes.
    other: bool,
}

/// What a read does with a table.
enum Use<'a> {
    /// It shows, counts or skips rows of it.
    Shown,
    /// It follows a many-to-many relationship of this table through it.
    Joins(usize, &'a Rel),
    /// A condition on related rows looks here for those that meet this.
    Sought(Vec<Predicate<'a>>),
    /// The same, or a join on the way there.
    Watched(&'static str),
}

/// A condition on rows of one table.
#[derive(Clone, Copy)]
enum Predicate<'a> {
    Policy(&'a Policy),
    Client(&'a Filter),
}

type Uses<'a> = Vec<(usize, Use<'a>)>;

impl<'a> Reader<'a> {
    /// Why a commit that wrote `touched` may execute a read of `page`: nothing
    /// for a closed one, and `Err` if the read does not read those tables.
    fn reasons(
        &self,
        before: &World,
        after: &World,
        touched: &BTreeSet<(usize, String)>,
        page: &'a Page,
    ) -> Result<BTreeSet<&'static str>, ()> {
        let mut uses = Vec::new();
        self.page(page, &mut uses);
        let mut reasons = BTreeSet::new();
        let mut aside = true;
        for (table, key) in touched {
            for (_, of) in uses.iter().filter(|(used, _)| used == table) {
                aside = false;
                for world in [before, after] {
                    if let Some(row) = world.tables[*table].get(key) {
                        reasons.extend(self.reason(world, *table, row, of));
                    }
                }
            }
        }
        if aside {
            return Err(());
        }
        Ok(reasons)
    }

    fn reason(&self, world: &World, table: usize, row: &Row, of: &Use) -> Option<&'static str> {
        let viewer = Viewer::new(world, self.role, self.claims);
        match of {
            Use::Watched(why) => Some(why),
            Use::Shown => {
                let policy = self.app.grant(self.role, table)?.rows.as_ref();
                let range = policy.map_or([Truth::True; 2], |p| self.policy(world, table, row, p));
                if range[1] != Truth::True {
                    return None;
                }
                match viewer.visible(table, row) {
                    Ok(false) => Some("database"),
                    _ => Some("seen"),
                }
            }
            Use::Joins(from, rel) => {
                let own = &self.app.tables[*from].key;
                let mut sources = world.tables[*from].values();
                let leads = sources.any(|source| {
                    let tied = own.iter().zip(&rel.keys).all(|(a, b)| source[a] == row[b]);
                    tied && viewer.visible(*from, source) != Ok(false)
                });
                leads.then_some("leads on")
            }
            Use::Sought(predicates) => {
                let met = all(predicates.iter().map(|predicate| match predicate {
                    Predicate::Policy(policy) => self.policy(world, table, row, policy),
                    Predicate::Client(filter) => self.filter(world, row, filter),
                }));
                (met[1] == Truth::True).then_some("leads on")
            }
        }
    }

    // ---- what a query reads ------------------------------------------------

    fn page(&self, page: &'a Page, uses: &mut Uses<'a>) {
        self.shown(page.table, page.filter.as_ref(), uses);
        self.fields(page.table, &page.fields, uses);
    }

    fn shown(&self, table: usize, filter: Option<&'a Filter>, uses: &mut Uses<'a>) {
        uses.push((table, Use::Shown));
        if let Some(policy) = self.app.grant(self.role, table).and_then(policy_of) {
            self.seek_policy(table, policy, false, false, uses);
        }
        if let Some(filter) = filter {
            self.seek_filter(table, filter, false, false, uses);
        }
    }

    fn fields(&self, table: usize, fields: &'a [Field], uses: &mut Uses<'a>) {
        let of = &self.app.tables[table];
        let join = |rel: &'a Rel, uses: &mut Uses<'a>| {
            if let Some(through) = rel.through {
                uses.push((through, Use::Joins(table, rel)));
            }
        };
        for field in fields {
            match field {
                Field::Typename | Field::Column(..) => {}
                Field::One(_, rel, fields) => {
                    let target = of.rel(rel).target;
                    self.shown(target, None, uses);
                    self.fields(target, fields, uses);
                }
                Field::Many(_, rel, page) => {
                    join(of.rel(rel), uses);
                    self.page(page, uses);
                }
                Field::Aggregate {
                    rel, filter, nodes, ..
                } => {
                    let rel = of.rel(rel);
                    join(rel, uses);
                    self.shown(rel.target, filter.as_ref(), uses);
                    self.fields(rel.target, nodes.as_deref().unwrap_or_default(), uses);
                }
            }
        }
    }

    /// The tables that the relationships in a policy on `table` read. `whole`: a
    /// relationship around this one has no index, so its tables are watched.
    fn seek_policy(
        &self,
        table: usize,
        policy: &'a Policy,
        absent: bool,
        whole: bool,
        uses: &mut Uses<'a>,
    ) {
        match policy {
            Policy::And(items) | Policy::Or(items) => {
                for item in items {
                    self.seek_policy(table, item, absent, whole, uses);
                }
            }
            Policy::Not(item) => self.seek_policy(table, item, true, whole, uses),
            Policy::Rel(field, item) => {
                let rel = self.app.tables[table].rel(field);
                let sought = vec![Predicate::Policy(item)];
                let whole = self.seek(table, rel, sought, absent, whole, uses);
                self.seek_policy(rel.target, item, false, whole, uses);
            }
            _ => {}
        }
    }

    fn seek_filter(
        &self,
        table: usize,
        filter: &'a Filter,
        absent: bool,
        whole: bool,
        uses: &mut Uses<'a>,
    ) {
        match filter {
            Filter::And(items) | Filter::Or(items) => {
                for item in items {
                    self.seek_filter(table, item, absent, whole, uses);
                }
            }
            Filter::Not(item) => self.seek_filter(table, item, true, whole, uses),
            Filter::Rel(field, item) => {
                let rel = self.app.tables[table].rel(field);
                let policy = self.app.grant(self.role, rel.target).and_then(policy_of);
                let mut sought = vec![Predicate::Client(item)];
                sought.extend(policy.map(Predicate::Policy));
                let whole = self.seek(table, rel, sought, absent, whole, uses);
                if let Some(policy) = policy {
                    self.seek_policy(rel.target, policy, false, whole, uses);
                }
                self.seek_filter(rel.target, item, false, whole, uses);
            }
            _ => {}
        }
    }

    /// One relationship of a condition. Returns whether its tables are watched.
    fn seek(
        &self,
        from: usize,
        rel: &'a Rel,
        sought: Vec<Predicate<'a>>,
        absent: bool,
        whole: bool,
        uses: &mut Uses<'a>,
    ) -> bool {
        let target = &self.app.tables[rel.target];
        let through = rel.through.map(|table| &self.app.tables[table]);
        let joins = through.is_none_or(|join| {
            indexes(join).any(|index| {
                let leads = index.iter().take(rel.target_keys.len());
                leads.filter(|name| rel.target_keys.contains(name)).count() == rel.target_keys.len()
            })
        });
        let found = joins && is_looked_up(target, &sought);
        let whole = whole || !found;
        let how = |sought| match (whole, absent) {
            (true, _) => Use::Watched("no index"),
            (_, true) => Use::Watched("absent"),
            _ => sought,
        };
        // Without an index each change to the two tables wakes the read.
        if whole {
            uses.push((from, Use::Watched("no index")));
        }
        uses.push((rel.target, how(Use::Sought(sought))));
        if let Some(through) = rel.through {
            uses.push((through, how(Use::Watched("leads on"))));
        }
        whole
    }

    // ---- what a row says -----------------------------------------------------

    fn policy(&self, world: &World, table: usize, row: &Row, policy: &Policy) -> Range {
        let ranges = |items: &[Policy]| -> Vec<Range> {
            let items = items.iter();
            items
                .map(|item| self.policy(world, table, row, item))
                .collect()
        };
        let ty = |column: &String| self.app.tables[table].column(column).ty;
        match policy {
            Policy::And(items) => all(ranges(items).into_iter()),
            Policy::Or(items) => any(ranges(items).into_iter()),
            // That a related row is not there is asked of the database.
            Policy::Not(item) if asks_for_rows(item) => OPEN,
            Policy::Not(item) => not(self.policy(world, table, row, item)),
            Policy::Cmp(column, op, rhs) => {
                let rhs = self.operand(ty(column), rhs);
                self.compare(world, &row[column], *op, &rhs)
            }
            Policy::In {
                column,
                values,
                negated,
            } => {
                let equal = values.iter().map(|value| {
                    let value = self.operand(ty(column), value);
                    self.compare(world, &row[column], Op::Eq, &value)
                });
                let found = any(equal);
                if *negated {
                    not(found)
                } else {
                    found
                }
            }
            // A JSON `null` is not SQL's, and the feed of changes cannot tell them
            // apart.
            Policy::IsNull(column, _) if row[column] == Cell::Json(Value::Null) => OPEN,
            Policy::IsNull(column, is_null) if !self.is_left_out(&row[column]) => {
                known(Some(matches!(row[column], Cell::Null) == *is_null))
            }
            Policy::IsNull(..) => OPEN,
            // Decided by the rows that it found, if an index finds them. If not,
            // the table of those is watched and this one all the same.
            Policy::Rel(..) => {
                let viewer = Viewer::new(world, self.role, self.claims);
                match viewer.meets(table, row, policy) {
                    Ok(met) => known(Some(met)),
                    Err(_) => OPEN,
                }
            }
        }
    }

    /// What the client asks beside the policy. Coarse: only what one column says.
    fn filter(&self, world: &World, row: &Row, filter: &Filter) -> Range {
        match filter {
            Filter::And(items) => all(items.iter().map(|i| self.filter(world, row, i))),
            Filter::Or(items) if !items.is_empty() => {
                any(items.iter().map(|i| self.filter(world, row, i)))
            }
            Filter::Column(column, Test::Is(op), rhs) if *rhs != Cell::Null => {
                self.compare(world, &row[column], *op, rhs)
            }
            _ => OPEN,
        }
    }

    fn operand(&self, ty: Ty, operand: &Operand) -> Cell {
        match operand {
            Operand::Lit(cell) => cell.clone(),
            Operand::Claim(name) => {
                let raw = self.claims.get(name).expect("whoever asks has the claims");
                let number = raw.parse().map(Cell::Int);
                match ty {
                    Ty::Text => Cell::Text(raw.clone()),
                    Ty::Time => Cell::Time(raw.clone()),
                    Ty::Int | Ty::Uint => number.expect("a number"),
                    Ty::Float => Cell::Float(raw.parse().expect("a number")),
                    Ty::Bool => Cell::Bool(matches!(raw.as_str(), "true" | "TRUE" | "1")),
                    Ty::Json | Ty::Bytes => unreachable!("no claim compares with these"),
                }
            }
        }
    }

    fn is_left_out(&self, value: &Cell) -> bool {
        self.other && matches!(value, Cell::Text(text) if text.len() > 1_024)
    }

    fn compare(&self, world: &World, value: &Cell, op: Op, rhs: &Cell) -> Range {
        if matches!(value, Cell::Null) || matches!(rhs, Cell::Null) {
            return known(None);
        }
        if matches!(op, Op::Like | Op::Ilike) || self.is_left_out(value) {
            return OPEN;
        }
        if let (Cell::Time(a), Cell::Time(b)) = (value, rhs) {
            if a.as_bytes().cmp(b.as_bytes()) != instant(a).cmp(&instant(b)) {
                return OPEN;
            }
        }
        let Ok(Some(order)) = world.compare(value, rhs) else {
            return OPEN;
        };
        known(Some(match op {
            Op::Eq => order.is_eq(),
            Op::Neq => order.is_ne(),
            Op::Gt => order.is_gt(),
            Op::Gte => order.is_ge(),
            Op::Lt => order.is_lt(),
            Op::Lte => order.is_le(),
            Op::Like | Op::Ilike => unreachable!("open"),
        }))
    }
}

fn asks_for_rows(policy: &Policy) -> bool {
    match policy {
        Policy::And(items) | Policy::Or(items) => items.iter().any(asks_for_rows),
        Policy::Not(item) => asks_for_rows(item),
        Policy::Rel(..) => true,
        _ => false,
    }
}

fn policy_of(grant: &spec::Grant) -> Option<&Policy> {
    grant.rows.as_ref()
}

fn indexes(table: &Table) -> impl Iterator<Item = &Vec<String>> {
    std::iter::once(&table.key).chain(&table.indexes)
}

/// Whether an equality of the condition names the first column of an index, or
/// one in each of its alternatives does.
fn is_looked_up(table: &Table, condition: &[Predicate]) -> bool {
    let first = |column: &String| indexes(table).any(|index| index.first() == Some(column));
    condition.iter().any(|predicate| match predicate {
        Predicate::Policy(policy) => match policy {
            Policy::And(items) => is_looked_up(
                table,
                &items.iter().map(Predicate::Policy).collect::<Vec<_>>(),
            ),
            Policy::Or(items) => {
                !items.is_empty()
                    && items
                        .iter()
                        .all(|item| is_looked_up(table, &[Predicate::Policy(item)]))
            }
            Policy::Cmp(column, Op::Eq, _) => first(column),
            Policy::In {
                column, negated, ..
            } => !negated && first(column),
            _ => false,
        },
        Predicate::Client(filter) => match filter {
            Filter::And(items) => is_looked_up(
                table,
                &items.iter().map(Predicate::Client).collect::<Vec<_>>(),
            ),
            Filter::Or(items) => {
                !items.is_empty()
                    && items
                        .iter()
                        .all(|item| is_looked_up(table, &[Predicate::Client(item)]))
            }
            Filter::Column(column, Test::Is(Op::Eq), rhs) => *rhs != Cell::Null && first(column),
            Filter::In(column, negated, _) => !negated && first(column),
            _ => false,
        },
    })
}
