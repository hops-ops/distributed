// One subscriber, to check the setup by hand: node watch.mjs user-0
// HS256_SECRET is JWT_SECRET, and ANON_KEY is ANON_KEY, of the stack's .env.
//
// A Postgres Changes subscription starts with the next change, so the client
// reads the rows itself. It waits until the subscription is live, reads, and
// then applies the changes, or a change between the two would be lost.
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { createClient } from "@supabase/supabase-js";

const user = process.argv[2] ?? "user-0";
const tokens = fileURLToPath(new URL("../token.mjs", import.meta.url));
const token = execFileSync(process.execPath, [tokens, "hs256", user], {
  encoding: "utf8",
}).trim();

const supabase = createClient("http://127.0.0.1:8000", process.env.ANON_KEY, {
  accessToken: async () => token,
});
const rows = new Map();
let early = [];

function apply({ eventType, new: row, old }) {
  if (eventType === "DELETE") rows.delete(old.id);
  else rows.set(row.id, { id: row.id, title: row.title });
}
const show = (what) =>
  console.log(new Date().toISOString(), what, JSON.stringify([...rows.values()]));

const channel = supabase.channel(`items-of-${user}`);
channel
  .on(
    "postgres_changes",
    // The policy already hides other users' rows. The filter repeats it because
    // Realtime checks filters before policies, and a filter is much cheaper.
    { event: "*", schema: "public", table: "items", filter: `owner_id=eq.${user}` },
    (change) => {
      if (early) return early.push(change);
      apply(change);
      show(change.eventType);
    },
  )
  // `SUBSCRIBED` only says that the channel is joined. This says that Postgres
  // Changes are on their way.
  .on("system", {}, async ({ extension, status, message }) => {
    if (extension !== "postgres_changes" || status !== "ok" || !early) return;
    const { data, error } = await supabase.from("items").select("id,title").order("id");
    if (error) throw error;
    for (const row of data) rows.set(row.id, row);
    early.forEach(apply);
    early = null;
    show(message);
  })
  .subscribe((status, error) => {
    if (error) console.error(status, error);
  });
