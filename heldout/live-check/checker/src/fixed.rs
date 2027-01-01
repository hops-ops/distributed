//! Two applications that were published for Hasura, with their tables, select
//! permissions and live queries in this framework's terms. The rows, users and
//! commits are generated like everywhere else. Both are in
//! <https://github.com/hasura/learn-graphql> at da7eeb06af65:
//!
//! - `slack`: tutorials/backend/hasura-auth-slack, the tables of
//!   `slack-backend/migrations` and the select rules of
//!   `tutorial-site/content/access-control`. It names no rule for the two
//!   member tables; here who is in a workspace or a channel sees its members.
//!   The direct messages (`user_message`), for which it has none either, are
//!   left out.
//! - `todo`: services/backend/hasura, `metadata/databases/default/tables`. Its
//!   view `online_users` is a table here. The live queries are those of the
//!   tutorials' todo application: one's own todos, the newest public ones, and
//!   who is online.
//!
//! In both a user is known by `x-user-id`, as by `X-Hasura-User-Id` there.

use super::{Generator, Purpose};
use crate::world::{Dir, Field, Filter, Page, Test};
use spec::{Cell, Column, Grant, Op, Operand, Policy, Rel, RelKind, Table, Ty};

const ROLE: &str = "user";

fn me(column: &str) -> Policy {
    Policy::Cmp(column.into(), Op::Eq, Operand::Claim("x-user-id".into()))
}

fn rel(field: &str, policy: Policy) -> Policy {
    Policy::Rel(field.into(), Box::new(policy))
}

fn columns(names: &str) -> Vec<Field> {
    let names = names.split_whitespace();
    names
        .map(|name| Field::Column(name.into(), name.into()))
        .collect()
}

fn with(names: &str, more: Vec<Field>) -> Vec<Field> {
    columns(names).into_iter().chain(more).collect()
}

fn one(field: &str, names: &str) -> Field {
    Field::One(field.into(), field.into(), columns(names))
}

fn many(field: &str, page: Page) -> Field {
    Field::Many(field.into(), field.into(), page)
}

fn count(rel: &str) -> Field {
    Field::Aggregate {
        alias: format!("{rel}_aggregate"),
        rel: rel.into(),
        filter: None,
        count: true,
        nodes: None,
    }
}

fn page(table: usize, order: &str, descending: bool, fields: Vec<Field>) -> Page {
    let dir = Dir {
        descending,
        nulls_first: None,
    };
    Page {
        table,
        filter: None,
        order: vec![(order.into(), dir)],
        limit: None,
        offset: None,
        fields,
    }
}

fn is(column: &str, cell: Cell) -> Option<Filter> {
    Some(Filter::Column(column.into(), Test::Is(Op::Eq), cell))
}

impl Generator {
    /// A table whose columns are `name: purpose`. The first is its key.
    fn fixed(&mut self, place: usize, name: &str, columns: &[(&str, Purpose, bool)]) -> Table {
        let made = columns.iter().map(|(column, purpose, nullable)| {
            let ty = match purpose {
                Purpose::Person | Purpose::Key | Purpose::Link(..) => Ty::Text,
                Purpose::Flag => Ty::Bool,
                Purpose::At => Ty::Time,
                _ => Ty::Text,
            };
            let key = (place, (*column).to_owned());
            self.purposes.insert(key, purpose.clone());
            Column {
                name: (*column).into(),
                ty,
                nullable: *nullable,
            }
        });
        let model = name
            .split('_')
            .map(|word| word[..1].to_uppercase() + &word[1..]);
        Table {
            model: model.collect(),
            name: name.into(),
            columns: made.collect(),
            key: vec![columns[0].0.into()],
            indexes: Vec::new(),
            rels: Vec::new(),
            exposed: true,
        }
    }

    /// Index every reference, or none: then the reads under a policy through
    /// a relationship execute for each change to its tables.
    fn index_links(&mut self, tables: &mut [Table]) {
        if !self.chance(0.6) {
            return;
        }
        for (place, table) in tables.iter_mut().enumerate() {
            for column in &table.columns {
                let purpose = &self.purposes[&(place, column.name.clone())];
                if matches!(purpose, Purpose::Link(..)) && table.key != [column.name.clone()] {
                    table.indexes.push(vec![column.name.clone()]);
                }
            }
        }
    }

    pub(super) fn slack(&mut self) -> (Vec<Table>, Vec<Grant>) {
        let to = |table: usize| Purpose::Link(table, "id".into());
        let (users, workspace, member, channel, channel_member, thread, message) =
            (0, 1, 2, 3, 4, 5, 6);
        let mut tables = vec![
            self.fixed(
                users,
                "users",
                &[
                    ("id", Purpose::Person, false),
                    ("name", Purpose::Note, false),
                    ("email", Purpose::Note, false),
                    ("display_name", Purpose::Note, true),
                    ("last_seen", Purpose::At, true),
                    ("password", Purpose::Note, false),
                ],
            ),
            self.fixed(
                workspace,
                "workspace",
                &[
                    ("id", Purpose::Key, false),
                    ("name", Purpose::Note, false),
                    ("owner_id", to(users), false),
                    ("url_slug", Purpose::State, false),
                ],
            ),
            self.fixed(
                member,
                "workspace_member",
                &[
                    ("user_id", to(users), false),
                    ("workspace_id", to(workspace), false),
                    ("type", Purpose::State, false),
                ],
            ),
            self.fixed(
                channel,
                "channel",
                &[
                    ("id", Purpose::Key, false),
                    ("name", Purpose::Note, false),
                    ("is_public", Purpose::Flag, false),
                    ("workspace_id", to(workspace), false),
                    ("created_by", Purpose::Owner, false),
                ],
            ),
            self.fixed(
                channel_member,
                "channel_member",
                &[
                    ("id", Purpose::Key, false),
                    ("channel_id", to(channel), false),
                    ("user_id", to(users), false),
                ],
            ),
            self.fixed(
                thread,
                "channel_thread",
                &[
                    ("id", Purpose::Key, false),
                    ("channel_id", to(channel), false),
                    ("created_at", Purpose::At, false),
                ],
            ),
            self.fixed(
                message,
                "channel_thread_message",
                &[
                    ("id", Purpose::Key, false),
                    ("user_id", to(users), false),
                    ("channel_thread_id", to(thread), false),
                    ("message", Purpose::Note, false),
                    ("created_at", Purpose::At, false),
                ],
            ),
        ];
        tables[member].key.push("workspace_id".into());
        for (child, key, parent, down, up) in [
            (workspace, "owner_id", users, "owner", "workspaces"),
            (member, "user_id", users, "user", "workspace_members"),
            (
                member,
                "workspace_id",
                workspace,
                "workspace",
                "workspace_members",
            ),
            (channel, "workspace_id", workspace, "workspace", "channels"),
            (
                channel_member,
                "channel_id",
                channel,
                "channel",
                "channel_members",
            ),
            (channel_member, "user_id", users, "user", "channel_members"),
            (thread, "channel_id", channel, "channel", "channel_threads"),
            (
                message,
                "channel_thread_id",
                thread,
                "channel_thread",
                "channel_thread_messages",
            ),
            (message, "user_id", users, "user", "channel_thread_messages"),
        ] {
            relate(&mut tables, child, key, parent, down, up);
        }
        self.index_links(&mut tables);
        let in_channel = || rel("channel", rel("channel_members", me("user_id")));
        let in_workspace = || rel("workspace", rel("workspace_members", me("user_id")));
        let public = "id name email display_name last_seen";
        let grants = vec![
            grant(
                users,
                Some(public),
                Some(Policy::Or(vec![
                    me("id"),
                    rel("workspace_members", in_workspace()),
                ])),
                None,
            ),
            grant(
                workspace,
                None,
                Some(Policy::Or(vec![
                    me("owner_id"),
                    rel("workspace_members", me("user_id")),
                ])),
                None,
            ),
            grant(member, None, Some(in_workspace()), None),
            grant(
                channel,
                None,
                Some(rel("channel_members", me("user_id"))),
                None,
            ),
            grant(channel_member, None, Some(in_channel()), None),
            grant(thread, None, Some(in_channel()), None),
            grant(
                message,
                None,
                Some(rel("channel_thread", in_channel())),
                None,
            ),
        ];
        (tables, grants)
    }

    pub(super) fn todo(&mut self) -> (Vec<Table>, Vec<Grant>) {
        let (users, todos, online) = (0, 1, 2);
        let mine = || Purpose::Link(users, "id".into());
        let mut tables = vec![
            self.fixed(
                users,
                "users",
                &[
                    ("id", Purpose::Person, false),
                    ("name", Purpose::Note, false),
                    ("last_seen", Purpose::At, true),
                ],
            ),
            self.fixed(
                todos,
                "todos",
                &[
                    ("id", Purpose::Key, false),
                    ("title", Purpose::Note, false),
                    ("is_completed", Purpose::Flag, false),
                    ("is_public", Purpose::Flag, false),
                    ("created_at", Purpose::At, false),
                    ("user_id", mine(), false),
                ],
            ),
            self.fixed(
                online,
                "online_users",
                &[("id", mine(), false), ("last_seen", Purpose::At, true)],
            ),
        ];
        relate(&mut tables, todos, "user_id", users, "user", "todos");
        relate(&mut tables, online, "id", users, "user", "online");
        self.index_links(&mut tables);
        let public = Policy::Cmp("is_public".into(), Op::Eq, Operand::Lit(Cell::Bool(true)));
        let grants = vec![
            grant(users, Some("id name"), None, Some(100)),
            grant(
                todos,
                None,
                Some(Policy::Or(vec![public, me("user_id")])),
                Some(100),
            ),
            grant(online, None, None, None),
        ];
        (tables, grants)
    }
}

pub(super) fn slack_queries() -> Vec<Page> {
    let messages = page(
        6,
        "created_at",
        false,
        with("id message created_at", vec![one("user", "id name")]),
    );
    vec![
        // The side bar: my workspaces with their channels and people.
        page(
            1,
            "name",
            false,
            with(
                "id name url_slug",
                vec![
                    one("owner", "id display_name"),
                    many(
                        "channels",
                        page(3, "name", false, columns("id name is_public")),
                    ),
                    count("workspace_members"),
                ],
            ),
        ),
        // A channel with its threads.
        page(
            3,
            "name",
            false,
            with(
                "id name",
                vec![
                    many(
                        "channel_members",
                        page(
                            4,
                            "id",
                            false,
                            with("id", vec![one("user", "name last_seen")]),
                        ),
                    ),
                    many(
                        "channel_threads",
                        Page {
                            limit: Some(3),
                            ..page(
                                5,
                                "created_at",
                                true,
                                with(
                                    "id created_at",
                                    vec![many("channel_thread_messages", messages.clone())],
                                ),
                            )
                        },
                    ),
                ],
            ),
        ),
        // The newest messages of all my channels.
        Page {
            limit: Some(5),
            ..page(6, "created_at", true, messages.fields)
        },
        page(
            0,
            "name",
            false,
            with(
                "id name email display_name last_seen",
                vec![count("workspace_members")],
            ),
        ),
    ]
}

pub(super) fn todo_queries() -> Vec<Page> {
    let public = |value| is("is_public", Cell::Bool(value));
    vec![
        Page {
            filter: public(false),
            ..page(1, "created_at", true, columns("id title is_completed"))
        },
        // Whether there is a newer public one.
        Page {
            filter: public(true),
            limit: Some(1),
            ..page(1, "created_at", true, columns("id created_at"))
        },
        Page {
            filter: public(true),
            limit: Some(10),
            ..page(
                1,
                "created_at",
                true,
                with("id title", vec![one("user", "name")]),
            )
        },
        page(2, "last_seen", true, with("id", vec![one("user", "name")])),
    ]
}

fn grant(table: usize, columns: Option<&str>, rows: Option<Policy>, limit: Option<u64>) -> Grant {
    Grant {
        role: ROLE.into(),
        table,
        columns: columns.map(|names| names.split_whitespace().map(str::to_owned).collect()),
        rows,
        limit,
        aggregations: true,
    }
}

fn relate(tables: &mut [Table], child: usize, key: &str, parent: usize, down: &str, up: &str) {
    for (from, to, field, kind) in [
        (child, parent, down, RelKind::BelongsTo),
        (parent, child, up, RelKind::HasMany),
    ] {
        tables[from].rels.push(Rel {
            field: field.into(),
            kind,
            target: to,
            keys: vec![key.into()],
            through: None,
            target_keys: Vec::new(),
        });
    }
}
