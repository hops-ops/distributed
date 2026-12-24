import { env } from '$env/dynamic/private';
import type { Handle } from '@sveltejs/kit';
import { sequence } from '@sveltejs/kit/hooks';
import { handle as authHandle } from './auth';

const program = env.DISTRIBUTED_PROGRAM_SEQUENCE
 ? import('@hops-ops/distributed/updates/server').then(({ openProgramHost }) =>
   openProgramHost(env.DISTRIBUTED_PROGRAM_ROOT ?? 'build', Number(env.DISTRIBUTED_PROGRAM_SEQUENCE)))
 : undefined;

const updates: Handle = async ({ event, resolve }) => {
 if (!program) return resolve(event);
 const host = await program;
 return host.respond(event.request) ?? resolve(event, {
  transformPageChunk: ({ html }) => html.replace('</head>', host.meta + '</head>')
 });
};

export const handle = sequence(updates, authHandle);
