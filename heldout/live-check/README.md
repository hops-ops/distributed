# Held-out check of incremental live queries

From a seed, this makes an application (tables, relationships, row and column
permissions), its users, their live queries and a stream of commits. It runs
them on two versions of the framework as real servers, with real WebSocket
clients, and judges every frame by an evaluation of its own.

| crate | |
| --- | --- |
| `spec` | the description of an application and its commits; knows no framework |
| `subject` | the application under test, on the framework's public API. The same bytes are built against both versions |
| `checker` | generator, evaluator, clients and comparison. Does not depend on the framework |

## Run it

From the repository root, with the old version in a worktree of its own:

```sh
git worktree add --detach target/old 13703f12
./heldout/live-check/check.sh --seeds 5 --commits 30
```

A run prints its seeds, and `--seed N` repeats one.
