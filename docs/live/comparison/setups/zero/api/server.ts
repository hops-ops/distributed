import { serve } from "@hono/node-server";
import { mustGetQuery } from "@rocicorp/zero";
import { handleQueryRequest } from "@rocicorp/zero/server";
import { Hono } from "hono";
import { jwtVerify } from "jose";
import { queries } from "./queries.ts";
import { schema } from "./schema.ts";

const secret = new TextEncoder().encode(process.env.HS256_SECRET);
const app = new Hono();

// zero-cache calls this when a client subscribes and when it checks a
// subscription again, not when a row changes. It forwards the client's token.
app.post("/query", async (c) => {
  const token = c.req.header("authorization")?.replace(/^Bearer /, "") ?? "";
  let userID: string | undefined;
  try {
    const { payload } = await jwtVerify(token, secret, {
      algorithms: ["HS256"],
      audience: "live-comparison",
      issuer: "https://live-comparison.invalid",
    });
    userID = payload.sub;
  } catch {
    // An invalid token is no user.
  }
  if (userID === undefined) return c.json({ error: "not signed in" }, 401);

  const ctx = { userID };
  const result = await handleQueryRequest({
    handler: (name, args) => mustGetQuery(queries, name).fn({ args, ctx }),
    schema,
    request: c.req.raw,
    userID,
  });
  return c.json(result);
});

serve({ fetch: app.fetch, port: 3000 });
