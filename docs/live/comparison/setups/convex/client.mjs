// One check of the setup by hand:
//   node client.mjs seed 1000        write the rows of 1,000 users
//   node client.mjs watch user-0     subscribe and print every result
//   node client.mjs write row-0-0    change that row
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { ConvexClient } from "convex/browser";
import { anyApi } from "convex/server";

const [command, argument] = process.argv.slice(2);
const tokens = fileURLToPath(new URL("../token.mjs", import.meta.url));
const user = command === "watch" ? argument : "writer";
const client = new ConvexClient("http://127.0.0.1:3210");
client.setAuth(async () =>
  execFileSync(process.execPath, [tokens, "es256", user], { encoding: "utf8" }).trim(),
);

if (command === "watch") {
  client.onUpdate(anyApi.reads.myItems, {}, (rows) => {
    console.log(new Date().toISOString(), JSON.stringify(rows));
  });
} else if (command === "write") {
  const title = `commit-${Date.now()}-`.padEnd(100, "x");
  await client.mutation(anyApi.writes.setTitles, { table: "items", keys: [argument], title });
  await client.close();
} else if (command === "seed") {
  const users = Number(argument);
  await client.mutation(anyApi.writes.seedFeed, {});
  for (let from = 0; from < users; from += 100) {
    await client.mutation(anyApi.writes.seedUsers, { from, to: Math.min(from + 100, users) });
  }
  await client.close();
} else {
  console.error("usage: node client.mjs seed <users> | watch <user> | write <row>");
  process.exit(1);
}
