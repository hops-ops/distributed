import { WEATHER } from '#mobpit';

// The server owns the first four indices. The other local sky presets
// have the same numbers in SkyCycle.
export const weatherPhases = [...WEATHER, 'snow', 'fog', 'cloudy', 'drizzle', 'fair'];
export const weatherModes = ['live', 'clear', 'rain', 'storm', 'snow', 'clearing', 'fog', 'cloudy', 'drizzle', 'fair'];
export const seasons = ['spring', 'summer', 'autumn', 'winter', 'live'];
