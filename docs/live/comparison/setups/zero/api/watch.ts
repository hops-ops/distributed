// One subscriber, to check the setup by hand: node watch.ts user-0
// HS256_SECRET is the secret of the API server.
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { Zero } from "@rocicorp/zero";
import { queries } from "./queries.ts";
import { schema } from "./schema.ts";

const userID = process.argv[2] ?? "user-0";
const tokens = fileURLToPath(new URL("../../token.mjs", import.meta.url));
const auth = execFileSync(process.execPath, [tokens, "hs256", userID], {
  encoding: "utf8",
}).trim();

const zero = new Zero({
  cacheURL: "http://localhost:4848",
  schema,
  userID,
  auth,
  context: { userID },
  kvStore: "mem",
});
zero.materialize(queries.myItems()).addListener((rows, state) => {
  console.log(new Date().toISOString(), state, JSON.stringify(rows));
});
