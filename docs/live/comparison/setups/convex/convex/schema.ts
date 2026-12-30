import { defineSchema, defineTable } from "convex/server";
import { v } from "convex/values";

// The tables of ../../../workload.md. Convex generates `_id`, so the workload's
// own id is `key`.
export default defineSchema({
  items: defineTable({ key: v.string(), ownerId: v.string(), title: v.string() })
    .index("by_key", ["key"])
    .index("by_owner", ["ownerId"]),
  feedItems: defineTable({ key: v.string(), feedId: v.string(), title: v.string() })
    .index("by_key", ["key"])
    .index("by_feed", ["feedId"]),
  projectMembers: defineTable({ projectId: v.string(), userId: v.string() })
    .index("by_user", ["userId"]),
  tasks: defineTable({ key: v.string(), projectId: v.string(), title: v.string() })
    .index("by_key", ["key"])
    .index("by_project", ["projectId"]),
  rankedItems: defineTable({
    key: v.string(),
    ownerId: v.string(),
    priority: v.number(),
    title: v.string(),
  })
    .index("by_key", ["key"])
    .index("by_owner_priority", ["ownerId", "priority"]),
});
