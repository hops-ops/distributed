//! Which reads a commit executes for each form a live read can take: nested
//! relationships, relationship conditions, counts and client filters.
//!
//! `cargo test … each_form -- --nocapture` prints the executions per commit.

use super::*;
use crate::graphql::rel;
use crate::table::TableSchema;

mod review;

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("posts")]
struct Post {
    #[id("post_id")]
    post_id: String,
    #[index]
    owner_id: String,
    title: String,
    #[readmodel(has_many = "Comment", foreign_key = "post_id")]
    comments: Vec<Comment>,
    #[readmodel(has_many = "Member", foreign_key = "post_id")]
    members: Vec<Member>,
    #[readmodel(
        many_to_many = "Tag",
        through = "post_tags",
        foreign_key = "post_id",
        target_foreign_key = "tag_id"
    )]
    tags: Vec<Tag>,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("comments")]
struct Comment {
    #[id("comment_id")]
    comment_id: String,
    #[index]
    post_id: Option<String>,
    author_id: String,
    hidden: bool,
    body: String,
    #[readmodel(belongs_to = "Post", foreign_key = "post_id")]
    post: Option<Box<Post>>,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("members")]
struct Member {
    #[id("member_id")]
    member_id: String,
    post_id: String,
    #[index]
    user_id: String,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("tags")]
struct Tag {
    #[id("tag_id")]
    tag_id: String,
    label: String,
}

#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("post_tags")]
#[readmodel(primary_key = ["post_id", "tag_id"])]
struct PostTag {
    post_id: String,
    #[index]
    tag_id: String,
    #[readmodel(has_many = "Vote", foreign_key = "post_id,tag_id")]
    votes: Vec<Vote>,
}

/// Hangs on a key of two columns.
#[derive(Clone, Serialize, Deserialize, ReadModel)]
#[table("votes")]
struct Vote {
    #[id("vote_id")]
    vote_id: String,
    post_id: String,
    tag_id: String,
    #[index]
    user_id: String,
}

fn registry() -> TableSchemaRegistry {
    let mut registry = TableSchemaRegistry::new();
    for schema in [
        Post::schema(),
        Comment::schema(),
        Member::schema(),
        Tag::schema(),
        PostTag::schema(),
        Vote::schema(),
    ] {
        registry.register_schema(schema.clone()).unwrap();
    }
    registry
}

fn open<M>(roles: &[&'static str]) -> ModelPermissions<M> {
    let all = || read().all_columns().aggregations();
    roles.iter().fold(ModelPermissions::new(), |granted, role| {
        granted.grant(*role, all())
    })
}

/// Every role reads every table: `owner` its own posts and the comments that
/// are not hidden from it, `author` its own comments, `member` the posts it is
/// a member of, `admin` everything.
fn engine(
    pool: impl Into<GraphqlPool>,
    changes: broadcast::Receiver<ReadModelChange>,
) -> GraphqlEngine {
    let user = |column: &str| col(column).eq(claim("x-user-id"));
    let all = || read().all_columns().aggregations();
    GraphqlEngine::builder(pool.into())
        .identity(IdentityConfig::dev_headers())
        .roles(&["owner", "author", "member", "admin"])
        .model::<Post>(
            open(&["author", "admin"])
                .grant("owner", all().rows(user("owner_id")))
                .grant("member", all().rows(rel("members", user("user_id")))),
        )
        .model::<Comment>(
            open(&["member", "admin"])
                .grant(
                    "owner",
                    all().rows(col("hidden").eq(false).or(user("author_id"))),
                )
                .grant("author", all().rows(user("author_id"))),
        )
        .model::<Member>(open(&["owner", "author", "member", "admin"]))
        .model::<Tag>(open(&["owner", "author", "member", "admin"]))
        .model::<PostTag>(open(&["owner", "author", "member", "admin"]))
        .model::<Vote>(open(&["owner", "author", "member", "admin"]))
        .statement_timeout(PATIENCE)
        .change_stream(changes)
        .build()
        .unwrap()
}

/// The first `keys` cells are the primary key.
fn put(
    schema: &'static TableSchema,
    keys: usize,
    cells: Vec<(&'static str, RowValue)>,
) -> TableMutation {
    let mut values = RowValues::new();
    for (column, value) in cells.clone() {
        values.insert(column, value);
    }
    TableMutation::UpsertRow(TableRowMutation {
        schema,
        key: RowKey::new(cells.into_iter().take(keys)),
        values,
        expected_version: ExpectedVersion::Any,
        mode: RowWriteMode::Upsert,
    })
}

fn text(value: impl Into<String>) -> RowValue {
    RowValue::String(value.into())
}

fn user(n: usize) -> String {
    format!("user-{n}")
}

fn post(id: &str, owner: &str, title: &str) -> TableMutation {
    let cells = vec![
        ("post_id", text(id)),
        ("owner_id", text(owner)),
        ("title", text(title)),
    ];
    put(Post::schema(), 1, cells)
}

fn comment(id: &str, post: &str, author: &str, hidden: bool, body: &str) -> TableMutation {
    let cells = vec![
        ("comment_id", text(id)),
        ("post_id", text(post)),
        ("author_id", text(author)),
        ("hidden", RowValue::Bool(hidden)),
        ("body", text(body)),
    ];
    put(Comment::schema(), 1, cells)
}

fn member(id: &str, post: &str, user: &str) -> TableMutation {
    let cells = vec![
        ("member_id", text(id)),
        ("post_id", text(post)),
        ("user_id", text(user)),
    ];
    put(Member::schema(), 1, cells)
}

fn tag(id: &str, label: &str) -> TableMutation {
    let cells = vec![("tag_id", text(id)), ("label", text(label))];
    put(Tag::schema(), 1, cells)
}

fn tagged(post: &str, tag: &str) -> TableMutation {
    let cells = vec![("post_id", text(post)), ("tag_id", text(tag))];
    put(PostTag::schema(), 2, cells)
}

fn vote(id: &str, post: &str, tag: &str, user: &str) -> TableMutation {
    let cells = vec![
        ("vote_id", text(id)),
        ("post_id", text(post)),
        ("tag_id", text(tag)),
        ("user_id", text(user)),
    ];
    put(Vote::schema(), 1, cells)
}

fn delete(mutation: TableMutation) -> TableMutation {
    let TableMutation::UpsertRow(row) = mutation else {
        unreachable!("the helpers above upsert");
    };
    TableMutation::DeleteRow(DeleteTableRowMutation {
        schema: row.schema,
        key: row.key,
        expected_version: ExpectedVersion::Any,
    })
}

/// Users, and rows of each table. User `n` owns post `p{n}`, wrote comment
/// `c{n}` on it, is a member of it, and it alone has tag `t{n}`.
const USERS: usize = 10;
/// For a statement or a connection: what is measured is never whether a loaded
/// machine keeps up.
pub(super) const PATIENCE: Duration = Duration::from_secs(120);

fn first_rows() -> Vec<TableMutation> {
    (0..USERS)
        .flat_map(|n| {
            let (p, t) = (format!("p{n}"), format!("t{n}"));
            [
                post(&p, &user(n), "first"),
                comment(&format!("c{n}"), &p, &user(n), false, "first"),
                member(&format!("m{n}"), &p, &user(n)),
                tag(&t, &format!("label-{n}")),
                tagged(&p, &t),
            ]
        })
        .collect()
}

/// A commit, who is sent a frame for it, and how many reads execute.
type Step = (&'static str, Vec<TableMutation>, Vec<usize>, usize);

struct Form {
    name: &'static str,
    role: &'static str,
    /// The table of its root field.
    root: &'static str,
    selection: fn(usize) -> String,
    steps: Vec<Step>,
}

fn forms() -> Vec<Form> {
    let stranger = "stranger";
    vec![
        Form {
            name: "has-many",
            role: "owner",
            root: "posts",
            selection: |_| "{ posts { title comments { body } } }".into(),
            steps: vec![
                (
                    "a comment on a held post",
                    vec![comment("n", "p3", stranger, false, "new")],
                    vec![3],
                    1,
                ),
                (
                    "one the owner may not see",
                    vec![comment("h", "p3", stranger, true, "new")],
                    vec![],
                    0,
                ),
                (
                    "one of the owner's, hidden from others",
                    vec![comment("o", "p3", &user(3), true, "new")],
                    vec![3],
                    1,
                ),
                (
                    "a comment on nobody's post",
                    vec![comment("x", "none", stranger, false, "new")],
                    vec![],
                    0,
                ),
                (
                    "it moves to another post",
                    vec![comment("n", "p5", stranger, false, "new")],
                    vec![3, 5],
                    2,
                ),
                (
                    "it is hidden",
                    vec![comment("n", "p5", stranger, true, "new")],
                    vec![5],
                    1,
                ),
                (
                    "it is deleted, seen by nobody",
                    vec![delete(comment("n", "p5", stranger, true, "new"))],
                    vec![],
                    0,
                ),
                (
                    "a held one is deleted",
                    vec![delete(comment("c4", "p4", "", false, ""))],
                    vec![4],
                    1,
                ),
                (
                    "a held post is retitled",
                    vec![post("p4", &user(4), "second")],
                    vec![4],
                    1,
                ),
                (
                    "a post changes hands",
                    vec![post("p4", &user(6), "second")],
                    vec![4, 6],
                    2,
                ),
                (
                    "a comment on it",
                    vec![comment("n", "p4", stranger, false, "new")],
                    vec![6],
                    1,
                ),
            ],
        },
        Form {
            name: "belongs-to",
            role: "author",
            root: "comments",
            selection: |_| "{ comments { body post { title } } }".into(),
            steps: vec![
                (
                    "a held parent changes",
                    vec![post("p3", stranger, "second")],
                    vec![3],
                    1,
                ),
                (
                    "another parent changes",
                    vec![post("none", stranger, "other")],
                    vec![],
                    0,
                ),
                (
                    "a child moves to it",
                    vec![comment("c3", "none", &user(3), false, "first")],
                    vec![3],
                    1,
                ),
                (
                    "it changes",
                    vec![post("none", stranger, "third")],
                    vec![3],
                    1,
                ),
                (
                    "the parent it left changes",
                    vec![post("p3", stranger, "third")],
                    vec![],
                    0,
                ),
                (
                    "the parent is deleted",
                    vec![delete(post("none", "", ""))],
                    vec![3],
                    1,
                ),
                (
                    "the parent is there again",
                    vec![post("none", stranger, "fourth")],
                    vec![3],
                    1,
                ),
            ],
        },
        Form {
            name: "many-to-many",
            role: "owner",
            root: "posts",
            selection: |_| "{ posts { title tags { label } } }".into(),
            steps: vec![
                ("a held tag changes", vec![tag("t3", "second")], vec![3], 1),
                ("a tag nobody has", vec![tag("new", "first")], vec![], 0),
                ("a post gets it", vec![tagged("p3", "new")], vec![3], 1),
                (
                    "another post gets it",
                    vec![tagged("p5", "new")],
                    vec![5],
                    1,
                ),
                ("it changes", vec![tag("new", "second")], vec![3, 5], 2),
                (
                    "a post loses it",
                    vec![delete(tagged("p3", "new"))],
                    vec![3],
                    1,
                ),
                ("it changes again", vec![tag("new", "third")], vec![5], 1),
                (
                    "nobody's post gets it",
                    vec![tagged("none", "new")],
                    vec![],
                    0,
                ),
            ],
        },
        Form {
            name: "count",
            role: "owner",
            root: "posts",
            selection: |_| "{ posts { comments_aggregate { aggregate { count } } } }".into(),
            steps: vec![
                (
                    "a row enters the set",
                    vec![comment("n", "p3", stranger, false, "new")],
                    vec![3],
                    1,
                ),
                (
                    "a row enters another set",
                    vec![comment("x", "none", stranger, false, "new")],
                    vec![],
                    0,
                ),
                (
                    "a row the reader may not count",
                    vec![comment("h", "p3", stranger, true, "new")],
                    vec![],
                    0,
                ),
                (
                    "a row of the set changes",
                    vec![comment("n", "p3", stranger, false, "newer")],
                    vec![],
                    1,
                ),
                (
                    "a row moves to another set",
                    vec![comment("n", "p5", stranger, false, "newer")],
                    vec![3, 5],
                    2,
                ),
                (
                    "a row leaves the set",
                    vec![comment("n", "p5", stranger, true, "newer")],
                    vec![5],
                    1,
                ),
                (
                    "a row of the set is deleted",
                    vec![delete(comment("c4", "p4", "", false, ""))],
                    vec![4],
                    1,
                ),
                // 4096 rows are held at most.
                (
                    "more rows than are held",
                    (0..4_097)
                        .map(|n| comment(&format!("many-{n}"), "p3", stranger, false, "new"))
                        .collect(),
                    vec![3],
                    1,
                ),
                (
                    "from then on any row executes it",
                    vec![comment("y", "none", stranger, false, "new")],
                    vec![],
                    1,
                ),
            ],
        },
        Form {
            name: "relationship policy",
            role: "member",
            root: "posts",
            selection: |_| "{ posts { post_id title } }".into(),
            steps: vec![
                (
                    "a held post changes",
                    vec![post("p3", stranger, "second")],
                    vec![3],
                    1,
                ),
                (
                    "a post without members",
                    vec![post("new", stranger, "first")],
                    vec![],
                    0,
                ),
                (
                    "a user becomes a member",
                    vec![member("n", "new", &user(4))],
                    vec![4],
                    1,
                ),
                (
                    "the post changes",
                    vec![post("new", stranger, "second")],
                    vec![4],
                    1,
                ),
                (
                    "a member of a post to come",
                    vec![member("l", "later", &user(5))],
                    vec![],
                    1,
                ),
                (
                    "the post comes",
                    vec![post("later", stranger, "first")],
                    vec![5],
                    1,
                ),
                (
                    "the membership moves",
                    vec![member("n", "p3", &user(4))],
                    vec![4],
                    1,
                ),
                (
                    "a membership ends",
                    vec![delete(member("m3", "", ""))],
                    vec![3],
                    1,
                ),
                (
                    "the post changes again",
                    vec![post("p3", stranger, "third")],
                    vec![4],
                    1,
                ),
            ],
        },
        Form {
            name: "relationship filter",
            role: "admin",
            root: "posts",
            selection: |n| {
                let user = user(n);
                format!("{{ posts(where: {{ members: {{ user_id: {{ _eq: \"{user}\" }} }} }}) {{ title }} }}")
            },
            steps: vec![
                (
                    "a held post changes",
                    vec![post("p3", stranger, "second")],
                    vec![3],
                    1,
                ),
                (
                    "a post nobody asks for",
                    vec![post("new", stranger, "first")],
                    vec![],
                    0,
                ),
                (
                    "a member is added",
                    vec![member("n", "new", &user(4))],
                    vec![4],
                    1,
                ),
                (
                    "a member goes",
                    vec![delete(member("m3", "", ""))],
                    vec![3],
                    1,
                ),
            ],
        },
        Form {
            name: "relationship filter through a join table",
            role: "admin",
            root: "posts",
            selection: |n| {
                format!(
                    "{{ posts(where: {{ tags: {{ tag_id: {{ _eq: \"t{n}\" }} }} }}) {{ title }} }}"
                )
            },
            steps: vec![
                (
                    "a held post changes",
                    vec![post("p3", stranger, "second")],
                    vec![3],
                    1,
                ),
                (
                    "a post nobody asks for",
                    vec![post("new", stranger, "first")],
                    vec![],
                    0,
                ),
                ("the post gets a tag", vec![tagged("new", "t4")], vec![4], 1),
                ("the tag goes", vec![delete(tag("t4", ""))], vec![4], 1),
            ],
        },
        Form {
            name: "relationship filter without an index",
            role: "admin",
            root: "posts",
            selection: |n| {
                let user = user(n);
                format!("{{ posts(where: {{ comments: {{ author_id: {{ _eq: \"{user}\" }} }} }}) {{ title }} }}")
            },
            steps: vec![
                (
                    "a held post changes",
                    vec![post("p3", stranger, "second")],
                    vec![3],
                    USERS,
                ),
                (
                    "any related row changes",
                    vec![comment("n", "none", stranger, false, "new")],
                    vec![],
                    USERS,
                ),
                (
                    "a related row is found",
                    vec![comment("n", "p3", &user(4), false, "new")],
                    vec![4],
                    USERS,
                ),
            ],
        },
        Form {
            name: "client filter",
            role: "admin",
            root: "tags",
            selection: |n| {
                let filter =
                    format!("label: {{ _eq: \"label-{n}\" }}, tag_id: {{ _neq: \"not\" }}");
                format!("{{ tags(where: {{ {filter} }}) {{ tag_id label }} }}")
            },
            steps: vec![
                (
                    "a row meets one filter",
                    vec![tag("new", "label-3")],
                    vec![3],
                    1,
                ),
                (
                    "a row meets no filter",
                    vec![tag("other", "nothing")],
                    vec![],
                    0,
                ),
                (
                    "a row meets half of one",
                    vec![tag("not", "label-3")],
                    vec![],
                    0,
                ),
                (
                    "a held row leaves for another",
                    vec![tag("new", "label-5")],
                    vec![3, 5],
                    2,
                ),
                (
                    "a held row is deleted",
                    vec![delete(tag("new", ""))],
                    vec![5],
                    1,
                ),
            ],
        },
        Form {
            name: "client pattern",
            role: "admin",
            root: "tags",
            selection: |n| {
                format!(
                    "{{ tags(where: {{ label: {{ _icontains: \"LABEL-{n}x\" }} }}) {{ tag_id }} }}"
                )
            },
            steps: vec![
                (
                    "a row meets one filter",
                    vec![tag("new", "a label-3x")],
                    vec![3],
                    USERS,
                ),
                (
                    "a held row is deleted",
                    vec![delete(tag("new", ""))],
                    vec![3],
                    1,
                ),
                (
                    "a row nobody holds is deleted",
                    vec![delete(tag("t1", ""))],
                    vec![],
                    0,
                ),
            ],
        },
        Form {
            name: "offset",
            role: "owner",
            root: "posts",
            selection: |_| "{ posts(offset: 1) { title comments { body } } }".into(),
            steps: vec![
                (
                    "a second post",
                    vec![post("q3", &user(3), "first")],
                    vec![3],
                    USERS,
                ),
                (
                    "a comment on it",
                    vec![comment("n", "q3", stranger, false, "new")],
                    vec![3],
                    1,
                ),
                (
                    "the first post goes",
                    vec![delete(post("p3", "", ""))],
                    vec![3],
                    USERS,
                ),
            ],
        },
    ]
}

async fn each_form_executes_only_the_reads_a_commit_alters<DB>(
    pool: &sqlx::Pool<DB>,
    store: &impl ReadModelWritePlanStore,
    engine: impl Fn() -> GraphqlEngine,
) where
    DB: sqlx::Database,
    for<'c> &'c sqlx::Pool<DB>: sqlx::Executor<'c, Database = DB>,
{
    for form in forms() {
        let clear = |table: &str| format!("DELETE FROM {table}");
        for table in ["posts", "comments", "members", "tags", "post_tags"] {
            let clear = sqlx::AssertSqlSafe(clear(table));
            sqlx::Executor::execute(pool, sqlx::raw_sql(clear))
                .await
                .unwrap();
        }
        let plan = TableWritePlan::new(first_rows());
        store.commit_write_plan(plan).await.unwrap();
        let engine = engine();
        let mut readers = Vec::new();
        for n in 0..USERS {
            let selection: &'static str = Box::leak((form.selection)(n).into_boxed_str());
            readers.push(Reader::open(&engine, session(form.role, &user(n), 0), selection).await);
        }
        assert_eq!(engine.live_producer_count(), USERS, "{}", form.name);
        let from = format!("FROM \"{}\" t0", form.root);
        let executions = |ran: &[String]| ran.iter().filter(|sql| sql.contains(&from)).count();

        for (label, mutations, sent, executed) in form.steps {
            let label = format!("{}: {label}", form.name);
            // What the commit cost before it was routed: every read of its
            // tables.
            let written = mutations.iter().map(|mutation| match mutation {
                TableMutation::UpsertRow(row) => row.schema.table_name.clone(),
                TableMutation::DeleteRow(row) => row.schema.table_name.clone(),
                TableMutation::PatchRow(row) => row.schema.table_name.clone(),
            });
            let unrouted = ReadModelChange::new(written);
            let publish = async { engine.change_hub().publish(unrouted) };
            let ((), ran) = statements(pool, settle(&engine, 1, publish)).await;
            assert_eq!(executions(&ran), USERS, "{label}, unrouted");
            assert_eq!(frames(&mut readers), [0; 0], "{label}, unrouted");

            let plan = TableWritePlan::new(mutations);
            let commit = settle(&engine, 1, store.commit_write_plan(plan));
            let (committed, ran) = statements(pool, commit).await;
            committed.unwrap();
            println!("{label}: {USERS} -> {}", executions(&ran));
            assert_eq!(frames(&mut readers), sent, "{label}");
            assert_eq!(executions(&ran), executed, "{label}");
            for reader in &readers {
                assert_eq!(reader.shows, reader.query(&engine).await, "{label}");
            }
        }
        drop(readers);
        while engine.live_producer_count() > 0 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }
}

#[cfg(feature = "sqlite")]
#[tokio::test]
async fn sqlite() {
    let counting = COUNTING.lock().await;
    let pool = crate::sqlx_repo::statement_count_tests::counted_sqlite_pool(&counting).await;
    let store = crate::SqliteRepository::new(pool.clone());
    store
        .bootstrap_table_schema_for_dev(&registry())
        .await
        .unwrap();
    let engine = || engine(pool.clone(), store.read_model_changes());
    each_form_executes_only_the_reads_a_commit_alters(&pool, &store, engine).await;
}

#[cfg(feature = "postgres")]
#[tokio::test]
async fn postgres() {
    let counting = COUNTING.lock().await;
    let Some((_schema, pool)) = crate::sqlx_repo::statement_count_tests::counted_postgres_pool(
        &counting,
        "DISTRIBUTED_TEST_POSTGRES_URL",
        "live_routing_forms",
    )
    .await
    else {
        return;
    };
    // Ten readers wait in line for the one connection.
    let patient = pool.options().clone().acquire_timeout(PATIENCE);
    let connect = pool.connect_options().as_ref().clone();
    let pool = patient.connect_with(connect).await.unwrap();
    let store = crate::PostgresRepository::new(pool.clone());
    store
        .bootstrap_table_schema_for_dev(&registry())
        .await
        .unwrap();
    let engine = || engine(pool.clone(), store.read_model_changes());
    each_form_executes_only_the_reads_a_commit_alters(&pool, &store, engine).await;
}
