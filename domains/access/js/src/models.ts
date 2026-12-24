export type OrgMembership = Readonly<{
	id: string;
	name: string;
	role: string;
}>;

export type OrgMember = Readonly<{
	id: string;
	name: string;
	email: string;
	role: string;
}>;

export type AccessState = Readonly<{
	orgs: readonly OrgMembership[];
	currentOrgId: string | null;
	members: readonly OrgMember[];
	features: Readonly<Record<string, boolean>>;
	roles: readonly string[];
}>;
