import { v } from "convex/values";
import { mutation, type MutationCtx } from "./_generated/server";

// All writes come from one user, the load generator's writer.
async function requireWriter(ctx: MutationCtx) {
  const identity = await ctx.auth.getUserIdentity();
  if (identity?.subject !== "writer") throw new Error("only the writer writes");
}

const titled = v.union(
  v.literal("items"),
  v.literal("feedItems"),
  v.literal("tasks"),
  v.literal("rankedItems"),
);

/** Set the title of one or more rows of one table, in one transaction. */
export const setTitles = mutation({
  args: { table: titled, keys: v.array(v.string()), title: v.string() },
  handler: async (ctx, { table, keys, title }) => {
    await requireWriter(ctx);
    for (const key of keys) {
      const row = await ctx.db
        .query(table)
        .withIndex("by_key", (q) => q.eq("key", key))
        .unique();
      if (row === null) throw new Error(`no ${table} row ${key}`);
      await ctx.db.patch(row._id, { title });
    }
  },
});

/** W5: move a row into or out of its owner's top ten. */
export const setPriority = mutation({
  args: { key: v.string(), priority: v.number() },
  handler: async (ctx, { key, priority }) => {
    await requireWriter(ctx);
    const row = await ctx.db
      .query("rankedItems")
      .withIndex("by_key", (q) => q.eq("key", key))
      .unique();
    if (row === null) throw new Error(`no rankedItems row ${key}`);
    await ctx.db.patch(row._id, { priority });
  },
});

/** W4: make a user a member of one more project. */
export const addMember = mutation({
  args: { projectId: v.string(), userId: v.string() },
  handler: async (ctx, member) => {
    await requireWriter(ctx);
    await ctx.db.insert("projectMembers", member);
  },
});

const title = "seed-".padEnd(100, "x");

/** The feed. Run it once. */
export const seedFeed = mutation({
  args: {},
  handler: async (ctx) => {
    await requireWriter(ctx);
    for (let i = 0; i < 50; i++) {
      await ctx.db.insert("feedItems", { key: `feed-${i}`, feedId: "public", title });
    }
  },
});

/**
 * The rows of users `from` to `to`, `to` excluded. Both must be multiples of
 * 10, because a project has 10 members. 100 users are at most 10,650 documents,
 * below the limit of 16,000 written by one mutation.
 */
export const seedUsers = mutation({
  args: { from: v.number(), to: v.number() },
  handler: async (ctx, { from, to }) => {
    await requireWriter(ctx);
    if (from % 10 !== 0 || to % 10 !== 0 || to - from > 100) {
      throw new Error("seed whole projects, at most 100 users at a time");
    }
    for (let u = from; u < to; u++) {
      const ownerId = `user-${u}`;
      const projectId = `project-${Math.floor(u / 10)}`;
      for (let i = 0; i < 5; i++) {
        await ctx.db.insert("items", { key: `row-${u}-${i}`, ownerId, title });
      }
      await ctx.db.insert("projectMembers", { projectId, userId: ownerId });
      if (u % 10 === 0) {
        for (let i = 0; i < 5; i++) {
          await ctx.db.insert("tasks", { key: `task-${u / 10}-${i}`, projectId, title });
        }
      }
      if (u < 10_000) {
        for (let i = 0; i < 100; i++) {
          await ctx.db.insert("rankedItems", {
            key: `ranked-${u}-${i}`,
            ownerId,
            priority: i,
            title,
          });
        }
      }
    }
  },
});
