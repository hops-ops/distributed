import {
	Operation_ScalarInputs,
	type Operation_ScalarInputs_Data
} from '../../distributed_cli/tests/fixtures/generated-operation';
import { createQueryClient, executeQuery, type QueryTransport } from '@hops-ops/distributed/query';

export function check(transport: QueryTransport) {
	const client = createQueryClient({ scope: 'public', transport });
	const inputs = { big: 42, id: 'a', where: {} };
	const result: Promise<Operation_ScalarInputs_Data> = executeQuery(
		transport,
		Operation_ScalarInputs,
		inputs
	);
	client.watch(Operation_ScalarInputs, inputs).subscribe(({ data }) => {
		data?.todos.forEach((item) => {
			item.id.toUpperCase();
			// @ts-expect-error Generated identity fields are private.
			void item._distributed_tenantId;
		});
	});
	// @ts-expect-error The operation requires the where variable.
	void client.query(Operation_ScalarInputs, { big: 42, id: 'a' });
	// @ts-expect-error Input types come from the artifact.
	void client.prefetch(Operation_ScalarInputs, { ...inputs, big: '42' });
	return result;
}
