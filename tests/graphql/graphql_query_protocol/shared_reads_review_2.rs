//! Second review of pull request 647: what one subscriber was issued is handed
//! to another when both have one scope. Who has one, and what they get when they
//! come, go, fall behind and take a frame in any order.
use std::collections::{BTreeMap, HashMap};

use super::shared_reads::tokens;
use super::*;
use distributed::command_dispatch::VerifiedPrincipal;
use distributed::graphql::claim;

type Stream = BoxStream<'static, async_graphql::Response>;

const READ: &str = "{ causal_query_views { title } }";
const PEOPLE: [&str; 2] = ["user", "admin"];

/// Everybody here may read every row of `causal_query_views`, and a policy of
/// another model reads a claim.
fn engine_of_many(repository: &Db, other_schema: bool) -> GraphqlEngine {
    let all = || read().all_columns();
    let mut causal = ModelPermissions::new();
    let mut legacy = ModelPermissions::new();
    for role in PEOPLE {
        causal = causal.grant(
            role,
            if other_schema {
                all().aggregations()
            } else {
                all()
            },
        );
        legacy = legacy.grant(role, all().rows(col("title").eq(claim("x-org"))));
    }
    GraphqlEngine::builder(repository.pool())
        .identity(IdentityConfig::dev_headers())
        .service_id(SERVICE_ID)
        .protocol_token_key(TEST_PROTOCOL_TOKEN_KEY)
        .roles(&PEOPLE)
        .model::<CausalQueryView>(causal)
        .model::<LegacyQueryView>(legacy)
        .client_application_surface("console", PEOPLE, ["user"])
        .client_application_surface("portal", PEOPLE, PEOPLE)
        .client_projectors([projector()])
        .change_stream(repository.read_model_changes())
        .statement_timeout(HUNG)
        .build()
        .unwrap()
}

/// Somebody, and what of them may be in a token.
#[derive(Clone)]
struct Guise {
    name: &'static str,
    /// Those with one of these are one scope.
    scope: &'static str,
    roles: &'static str,
    surface: Option<(&'static str, &'static [&'static str])>,
    who: Option<&'static str>,
    claims: &'static [(&'static str, &'static str)],
}

const fn guise(name: &'static str, scope: &'static str, roles: &'static str) -> Guise {
    Guise {
        name,
        scope,
        roles,
        surface: None,
        who: None,
        claims: &[],
    }
}

fn guises() -> Vec<Guise> {
    let with = |guise: Guise, change: fn(&mut Guise)| {
        let mut guise = guise;
        change(&mut guise);
        guise
    };
    vec![
        guise("nobody", "nobody", "user"),
        with(guise("nobody, in red", "nobody", "user"), |one| {
            one.claims = &[("x-color", "red")]
        }),
        with(guise("nobody, by a user id", "a user id", "user"), |one| {
            one.claims = &[("x-user-id", "somebody")]
        }),
        with(guise("nobody of org 1", "org 1", "user"), |one| {
            one.claims = &[("x-org", "1")]
        }),
        with(guise("nobody of org 2", "org 2", "user"), |one| {
            one.claims = &[("x-org", "2")]
        }),
        with(guise("nobody of org 01", "org 01", "user"), |one| {
            one.claims = &[("x-org", "01")]
        }),
        with(guise("alice", "alice", "user"), |one| {
            one.who = Some("alice")
        }),
        with(guise("alice, in blue", "alice", "user"), |one| {
            one.who = Some("alice");
            one.claims = &[("x-color", "blue")];
        }),
        with(guise("alice of org 1", "alice org 1", "user"), |one| {
            one.who = Some("alice");
            one.claims = &[("x-org", "1")];
        }),
        with(guise("bob", "bob", "user"), |one| one.who = Some("bob")),
        with(guise("Alice", "Alice", "user"), |one| {
            one.who = Some("Alice")
        }),
        with(guise("alice, an admin", "alice admin", "admin"), |one| {
            one.who = Some("alice")
        }),
        with(
            guise("alice at the console", "alice console", "admin,user"),
            |one| {
                one.who = Some("alice");
                one.surface = Some(("console", &["user"]));
            },
        ),
        with(
            guise("alice at the console, a user", "alice console user", "user"),
            |one| {
                one.who = Some("alice");
                one.surface = Some(("console", &["user"]));
            },
        ),
        with(
            guise("alice at the portal", "alice portal", "user"),
            |one| {
                one.who = Some("alice");
                one.surface = Some(("portal", &PEOPLE));
            },
        ),
        // Only the roles it has say that this is another scope.
        with(
            guise(
                "alice at the portal, both",
                "alice portal both",
                "admin,user",
            ),
            |one| {
                one.who = Some("alice");
                one.surface = Some(("portal", &PEOPLE));
            },
        ),
    ]
}

impl Guise {
    fn asks(
        &self,
        engine: &GraphqlEngine,
        kind: &str,
        cursors: Option<&Value>,
    ) -> (Session, Request) {
        let mut distributed = json!({});
        if let Some((name, schema)) = &self.surface {
            let manifest = engine
                .client_manifest_for_application(name, &PEOPLE, schema)
                .unwrap();
            distributed["client"] = json!({
                "surface": {
                    "kind": "application", "name": name,
                    "eligible_roles": ["admin", "user"], "schema_roles": sorted(schema),
                },
                "schemaHash": manifest.schema_fingerprint,
            });
        }
        if let Some(cursors) = cursors {
            distributed["resume"] = json!({ "cursors": cursors });
        }
        let request = json!({
            "query": format!("{kind} {READ}"),
            "extensions": { "distributed": distributed },
        });
        let mut request: Request = serde_json::from_value(request).unwrap();
        if let Some(who) = self.who {
            request = request.data(VerifiedPrincipal::internal(who).unwrap());
        }
        let mut session = Session::new();
        session.set("x-roles", self.roles);
        session.set("x-org", "0");
        for (claim, value) in self.claims {
            session.set(*claim, *value);
        }
        (session, request)
    }

    fn follows(&self, engine: &GraphqlEngine, cursors: Option<&Value>) -> Stream {
        let (session, request) = self.asks(engine, "subscription", cursors);
        engine.execute_stream(&session, request)
    }

    async fn queries(&self, engine: &GraphqlEngine) -> Value {
        let (session, request) = self.asks(engine, "query", None);
        wire_response(engine.execute(&session, request).await)
    }
}

fn sorted(roles: &[&'static str]) -> Vec<&'static str> {
    let mut roles = roles.to_vec();
    roles.sort_unstable();
    roles
}

/// One epoch, so that a cursor is the same in every run.
async fn fixed_epoch(repository: &Db) {
    for table in ["partitions", "changes", "records", "observations"] {
        let fixed = format!("UPDATE projection_{table} SET change_epoch = 'one epoch'");
        repository.execute(fixed).await;
    }
}

/// `TOKENS=<file>` writes every token of every guise, to compare two versions
/// of the engine. In any case nobody has a token of another scope, those of one
/// have all of them in common, and they are those of the guise's own query.
pub async fn tokens_are_those_of_ones_own_scope(db: Db) {
    let ProtocolFixture {
        repository, bus, ..
    } = protocol_fixture_with_retention(db, 100).await;
    fixed_epoch(&repository).await;
    let mut all = BTreeMap::<String, (String, Vec<String>)>::new();
    for other_schema in [false, true] {
        let engine = engine_of_many(&repository, other_schema);
        // Everybody twice, and all of the others between the two: whoever takes
        // a frame does so while the tokens of every other scope are kept.
        let guises = [guises(), guises()].concat();
        let mut streams = Vec::new();
        let mut note = |guise: &Guise, moment: &str, frame: &Value| {
            let key = format!("{other_schema} {} {moment}", guise.name);
            let of = (format!("{other_schema} {}", guise.scope), tokens(frame));
            assert_eq!(all.entry(key).or_insert_with(|| of.clone()), &of);
        };
        for guise in &guises {
            let mut stream = guise.follows(&engine, None);
            let frame = next_wire_frame(&mut stream).await;
            note(guise, "opens", &frame);
            streams.push((guise, stream, distributed_envelope(&frame)["live"].clone()));
        }
        println!("{} producers", engine.live_producer_count());
        let sequence = if other_schema { 3 } else { 2 };
        project_item(&repository, &bus, sequence, &format!("row {sequence}")).await;
        // The first of a scope takes the frame before the last of it is asked.
        for (guise, stream, _) in &mut streams {
            let frame = next_wire_frame(stream).await;
            note(guise, "shared", &frame);
            let mut query = guise.queries(&engine).await;
            let protocol = distributed_envelope(&frame);
            let own = distributed_envelope(&query)["snapshot"].clone();
            for member in ["scopeToken", "records", "indexes"] {
                assert_eq!(protocol["snapshot"][member], own[member], "{}", guise.name);
            }
            assert_eq!(frame["data"], query["data"].take());
        }
        for (guise, _, live) in &streams {
            let mut stream = guise.follows(&engine, Some(&live["cursors"]));
            let frame = next_wire_frame(&mut stream).await;
            assert_eq!(distributed_envelope(&frame)["live"]["reset"], false);
            note(guise, "resumes", &frame);
        }
    }
    let mut owners = HashMap::new();
    let mut of_scope = HashMap::new();
    for (key, (scope, tokens)) in &all {
        assert!(tokens.len() > 4);
        let moment = key.rsplit(' ').next();
        let others = of_scope.entry((scope, moment)).or_insert(tokens);
        assert_eq!(*others, tokens, "{key} has those of {scope}");
        for token in tokens {
            let owner = owners.entry(token).or_insert(scope);
            assert_eq!(*owner, scope, "{token}");
        }
    }
    if let Some(file) = std::env::var_os("TOKENS") {
        let lines = all.iter().flat_map(|(key, (_, tokens))| {
            let tokens = tokens.iter().enumerate();
            tokens.map(move |(at, token)| format!("{key} {at} {token}\n"))
        });
        let mut file = std::path::PathBuf::from(file).into_os_string();
        file.push(if repository.is_postgres() {
            ".postgres"
        } else {
            ".sqlite"
        });
        std::fs::write(file, lines.collect::<String>()).unwrap();
    }
}

struct Follower {
    guise: Guise,
    stream: Stream,
    /// The position its last frame showed.
    at: Option<u64>,
    /// Its first frame starts over, or replays from here.
    from: Option<Option<u64>>,
}

/// People come, go, resume from their own places and from those of others, fall
/// behind and take what is there in any order, and nobody waits for anybody.
/// Whoever takes a frame first and whoever never does, each frame has the tokens
/// of its own scope only, goes forward, and replays exactly what was missed.
pub async fn whoever_takes_a_frame_in_whatever_order_gets_their_own(db: Db) {
    let number = |name: &str, or: u64| {
        std::env::var(name).map_or(or, |value| value.parse().expect("a number"))
    };
    let (seed, steps) = (number("REVIEW_SEED", 1), number("REVIEW_STEPS", 400));
    let ProtocolFixture {
        repository, bus, ..
    } = protocol_fixture_with_retention(db, 1_000_000).await;
    let engine = engine_of_many(&repository, false);
    let guises = guises();
    let mut dice = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut roll = move |sides: usize| {
        dice ^= dice << 13;
        dice ^= dice >> 7;
        dice ^= dice << 17;
        (dice >> 16) as usize % sides
    };
    let mut sequence = 1;
    let mut owners: HashMap<String, &'static str> = HashMap::new();
    let mut places: Vec<(&'static str, u64, Value)> = Vec::new();
    let mut followers: Vec<Follower> = Vec::new();
    let (mut shared, mut skipped, mut frames, mut resets) = (0, 0, 0, 0);
    let (mut slowest_frame, mut slowest_commit) = (Duration::ZERO, Duration::ZERO);
    for step in 0..steps {
        match roll(12) {
            0..=2 => {
                sequence += 1;
                let asked = tokio::time::Instant::now();
                project_item(&repository, &bus, sequence, &format!("row {sequence}")).await;
                slowest_commit = slowest_commit.max(asked.elapsed());
            }
            3 | 4 if followers.len() < 24 => {
                let guise = guises[roll(guises.len())].clone();
                let place = (roll(2) == 0 && !places.is_empty())
                    .then(|| places[roll(places.len())].clone());
                let cursors = place.as_ref().map(|(_, _, cursors)| cursors);
                let stream = guise.follows(&engine, cursors);
                let from = place.map(|(scope, at, _)| (scope == guise.scope).then_some(at));
                followers.push(Follower {
                    guise,
                    stream,
                    at: None,
                    from,
                });
            }
            5 if followers.len() > 6 => drop(followers.swap_remove(roll(followers.len()))),
            6 => tokio::time::sleep(Duration::from_millis(roll(150) as u64)).await,
            _ if followers.is_empty() => {}
            _ => {
                let one = roll(followers.len());
                let follower = &mut followers[one];
                // Only who has seen everything may wait for ever.
                if follower.at == Some(sequence) {
                    continue;
                }
                let asked = tokio::time::Instant::now();
                let frame = next_wire_frame(&mut follower.stream).await;
                slowest_frame = slowest_frame.max(asked.elapsed());
                frames += 1;
                let name = follower.guise.name;
                for token in tokens(&frame) {
                    let owner = owners.entry(token).or_insert(follower.guise.scope);
                    assert_eq!(*owner, follower.guise.scope, "{seed}, step {step}: {name}");
                }
                let protocol = distributed_envelope(&frame);
                let cursors = protocol["live"]["cursors"].clone();
                let position = cursors[0]["position"].as_str().unwrap();
                let position: u64 = position.parse().unwrap();
                let title = format!("row {position}");
                if position > 1 {
                    assert_eq!(frame["data"]["causal_query_views"][0]["title"], title);
                }
                let causes = protocol["snapshot"]["observations"].as_array().unwrap();
                let causes = causes.iter().map(|one| one["causationId"].clone());
                let reset = protocol["live"]["reset"] == true;
                let (from, starts_over) = match (follower.at, follower.from) {
                    (Some(at), _) => (at, false),
                    (None, None) => (position, false),
                    (None, Some(None)) => (position, true),
                    (None, Some(Some(at))) => (at, false),
                };
                assert_eq!(
                    reset, starts_over,
                    "{seed}, step {step}: {name} at {:?} from {:?}, now {position} of {sequence}: {}",
                    follower.at, follower.from, protocol["live"]
                );
                assert!(
                    follower.at.is_none_or(|at| at < position),
                    "{name} goes back"
                );
                let missed =
                    (from + 1..=position).map(|at| json!(format!("query-protocol-command-{at}")));
                assert_eq!(
                    causes.collect::<Vec<_>>(),
                    missed.collect::<Vec<_>>(),
                    "{seed}, step {step}: {name} from {from}"
                );
                resets += usize::from(reset);
                match follower.at.map(|at| position - at) {
                    Some(1) => shared += 1,
                    Some(_) => skipped += 1,
                    None => {}
                }
                follower.at = Some(position);
                places.push((follower.guise.scope, position, cursors));
            }
        }
    }
    println!(
        "seed {seed}: {frames} frames, {shared} of the next commit, {skipped} of several, \
         {resets} resets, {} tokens, {sequence} commits; the slowest frame {slowest_frame:?}, \
         the slowest commit {slowest_commit:?}",
        owners.len()
    );
    assert!(shared > 5 && skipped > 5 && resets > 5);
}
