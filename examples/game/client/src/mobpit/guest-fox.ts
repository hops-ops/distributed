/** Developer switch for the shared Fox guest. Off unless habitats and guest=fox. */
export function guestFoxEnabled(habitats: boolean, guest: string | null): boolean {
	return habitats && guest === 'fox';
}
