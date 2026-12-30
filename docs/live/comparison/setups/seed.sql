-- Rows of ../workload.md. Give the number of users: psql -v users=100000
-- Titles are 100 bytes, as in tests/graphql/graphql_live_load.rs.

-- 5 rows for every user.
insert into items
select format('row-%s-%s', u, i), format('user-%s', u), rpad('seed-', 100, 'x')
from generate_series(0, :users - 1) u, generate_series(0, 4) i;

-- One feed of 50 rows that everybody may read.
insert into feed_items
select format('feed-%s', i), 'public', rpad('seed-', 100, 'x')
from generate_series(0, 49) i;

-- Projects of 10 members and 5 tasks. Every user is in one.
insert into project_members
select format('project-%s', u / 10), format('user-%s', u)
from generate_series(0, :users - 1) u;

insert into tasks
select format('task-%s-%s', p, i), format('project-%s', p), rpad('seed-', 100, 'x')
from generate_series(0, (:users - 1) / 10) p, generate_series(0, 4) i;

-- 100 rows for each of the first 10,000 users, priorities 0 to 99.
insert into ranked_items
select format('ranked-%s-%s', u, i), format('user-%s', u), i, rpad('seed-', 100, 'x')
from generate_series(0, least(:users, 10000) - 1) u, generate_series(0, 99) i;

analyze;
