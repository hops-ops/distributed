import { WEATHER } from '#mobpit';

// The server owns the first four indices. The other local sky presets
// have the same numbers in both renderers' shared SkyCycle.
export const weatherPhases = [...WEATHER, 'snow', 'fog', 'cloudy', 'drizzle', 'fair'];
export const weatherModes = ['live', 'clear', 'rain', 'storm', 'snow', 'clearing', 'fog', 'cloudy', 'drizzle', 'fair'];
export const seasons = ['spring', 'summer', 'autumn', 'winter', 'live'];

/** Keep the cut under the selected light after a renderer switch. Only
 * public, supported controls may cross this navigation. A moving clock
 * updates its slider each frame without rewriting the address bar. */
export function carrySky(source: URLSearchParams, target: URLSearchParams, solarHour?: number) {
	const weather = source.get('weather') ?? '';
	if (weatherModes.includes(weather)) target.set('weather', weather);
	// The local moving storm front has no WebGL equivalent.
	if (weather === 'front') target.set('weather', 'storm');
	const season = source.get('season') ?? '';
	if (seasons.includes(season)) target.set('season', season);
	if (source.get('flashes') === '0') target.set('flashes', '0');
	const rate = source.get('rate') ?? '';
	const moving = ['60', '360', '1440'].includes(rate);
	if (moving) target.set('rate', rate);
	const hour = moving && solarHour !== undefined ? solarHour : Number(source.get('hour') || NaN);
	if (hour >= 0 && hour < 24) target.set('hour', String(Number(hour.toFixed(4)) % 24));
}
