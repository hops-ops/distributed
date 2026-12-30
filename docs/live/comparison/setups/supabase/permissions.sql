-- After ../schema.sql. The row policies, and the tables Realtime follows.

-- The signed-in user, as Realtime and PostgREST both set it. `auth.uid()` is
-- the usual spelling, but it wants a UUID and the workload's ids are text.
create function public.signed_in_user() returns text
  language sql stable
  as $$
    select nullif(current_setting('request.jwt.claims', true), '')::jsonb ->> 'sub'
  $$;

alter table items enable row level security;
alter table feed_items enable row level security;
alter table project_members enable row level security;
alter table tasks enable row level security;
alter table ranked_items enable row level security;

create policy "own rows" on items for select to authenticated
  using (owner_id = (select public.signed_in_user()));
create policy "everybody" on feed_items for select to authenticated
  using (true);
create policy "own memberships" on project_members for select to authenticated
  using (user_id = (select public.signed_in_user()));
create policy "tasks of my projects" on tasks for select to authenticated
  using (exists (
    select from project_members member
    where member.project_id = tasks.project_id
      and member.user_id = (select public.signed_in_user())
  ));
create policy "own rows" on ranked_items for select to authenticated
  using (owner_id = (select public.signed_in_user()));

grant select on items, feed_items, project_members, tasks, ranked_items to authenticated;

alter publication supabase_realtime
  add table items, feed_items, project_members, tasks, ranked_items;
