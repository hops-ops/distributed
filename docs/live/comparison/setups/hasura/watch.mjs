// One subscriber, to check the setup by hand: node watch.mjs user-0 MyItems
// HS256_SECRET is the secret in HASURA_GRAPHQL_JWT_SECRET. The second argument
// is an operation of subscriptions.graphql.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { createClient } from "graphql-ws";

const [user = "user-0", operationName = "MyItems"] = process.argv.slice(2);
const file = (name) => fileURLToPath(new URL(name, import.meta.url));
const token = execFileSync(process.execPath, [file("../token.mjs"), "hs256", user], {
  encoding: "utf8",
}).trim();

const client = createClient({
  url: "ws://127.0.0.1:8080/v1/graphql",
  connectionParams: { headers: { Authorization: `Bearer ${token}` } },
});
const query = readFileSync(file("subscriptions.graphql"), "utf8");
for await (const result of client.iterate({ query, operationName })) {
  console.log(new Date().toISOString(), JSON.stringify(result));
}
