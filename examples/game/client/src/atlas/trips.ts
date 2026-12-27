/** Player instructions only. Each trip is an ordinary deep link. No renderer
 * initialization, room query, network session or uploaded image on this page. */
type Stop = {
	key: string;
	title: string;
	section: string;
	photo: string;
	action: string;
	guide: string;
	tips: string;
	href: string;
	extra?: [label: string, href: string];
};
export const trips: Stop[] = [
	{
		key: 'ford',
		title: 'Meadow Ford',
		section: 'Water',
		photo: 'ford',
		action: 'Wade through the arch',
		guide:
			'Head north with [W]. Open [M] and select Passage to see the riverbed beneath you. Cross the arch and climb the far bank.',
		tips: 'The bottom slopes away from the grass into the stream. Look for a continuous waterline and a steady wading stride as the next room takes over.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.22.-16&weather=live&toward=north',
		extra: ['Cross two more gates', '/mobpit/webgpu/?world=habitats&zone=pit.4.20&toward=north&weather=live']
	},
	{
		key: 'falls',
		title: 'Reedwater Falls',
		section: 'Water',
		photo: 'falls',
		action: 'Follow the current',
		guide:
			'Press [L] to find the falls. Walk up to the plunge pool. Open [B] to compare the weather at the spring with the forecast.',
		tips: 'Rain and thaw fill linked basins. Overflow takes time to reach lower rooms. The falling sheet, foam and mist change with the water supply.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.6.-8&weather=live&find=fall'
	},
	{
		key: 'ice',
		title: 'Ice Crossing',
		section: 'Water',
		photo: 'ice',
		action: 'Test the ice',
		guide:
			'Press [M] to look for intact ice. Step onto a plate, then dash with [E]. If the pool has thawed, follow the bearing to its source.',
		tips: 'A broken plate drops you into the water. The same gap is open for the next player. During a thaw, look for ice separating from the falls.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.-9.-16&weather=live&find=fall',
		extra: ['Visit Frozen Spring', '/mobpit/webgpu/?world=habitats&zone=pit.10.-17&weather=clear&hour=14.8&find=fall']
	},
	{
		key: 'skiff',
		title: 'Open Channel',
		section: 'Water',
		photo: 'channel',
		action: 'Row the channel',
		guide:
			'Board with [F]. Hold [W] and steer north by dragging. Pass through two gates to reach room 6, 10. Turn around and row back.',
		tips: 'The boat pitches under the rider. Its wake drifts across the boundary. Try turning onto a shallow bank and watch how the hull reacts.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.6.8&weather=clear&toward=north&sea=windsea'
	},
	{
		key: 'shore',
		title: 'Shell Strand',
		section: 'Water',
		photo: 'strand',
		action: 'Walk the strand',
		guide:
			'Press [V] for first person. Walk towards the break and follow the foam line along the beach. Turn to look back at the wet sand.',
		tips: 'Watch the crest rise, curl and collapse. Spray falls behind the wave and the beach drains before the last white streaks disappear.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.10.-7&weather=clear&hour=15.4&toward=west&sea=windsea'
	},
	{
		key: 'reef',
		title: 'Reef Garden',
		section: 'Water',
		photo: 'reef',
		action: 'Dive into the reef',
		guide:
			'Follow the dive bearing. Leave the boat with [F] if seated. Press [V] and hold [X] to descend. Swim with [W] and release [X] to surface.',
		tips: 'Look up through the shoal. Bands of light move over the coral, the water filters distant colours and the sound changes as your head breaks the surface.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.-16.29&weather=clear&hour=15.8&find=deep'
	},
	{
		key: 'airfield',
		title: 'Kestrel Sound',
		section: 'Flight',
		photo: 'kestrel',
		action: 'Fly the islands',
		guide:
			'Walk to the marked side of the helicopter or plane. Stop and hold [F] at the door. Once seated, press [R] to start. Press [V] to look out through the windshield.',
		tips:
			'In the helicopter, wait for the rotor to spin up and hold [Space] to lift. In the plane, hold [W] to accelerate down the runway and raise the nose with [Space] at 34 kt. Press [M] to cycle landing sites.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.428.-106'
	},
	{
		key: 'meadow',
		title: 'Wildflower Meadow',
		section: 'Growth',
		photo: 'meadow',
		action: 'Walk through the grass',
		guide:
			'Hold [W] to walk toward the river. Drag the camera around to watch the grass spring back in your tracks. Press [V] to look across the flowers in first person.',
		tips: 'Press B and open Land, then Grass fields. Turn up the wind and watch it move the seed heads. Change the season under Sky & sea to see the field turn to straw.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.2.-7&weather=clear&hour=16.4&season=summer&toward=east&camera=close&grass=lush',
		extra: ['Walk the hillside', '/mobpit/webgpu/?world=habitats&zone=pit.-22.15&weather=clear&hour=16.3&season=summer&toward=north&camera=close&grassWind=1.4']
	},
	{
		key: 'garden',
		title: 'Kitchen Garden',
		section: 'Growth',
		photo: 'garden',
		action: 'Harvest and replant',
		guide:
			'Browse seeds with [I] before harvesting. Press [F] to pick a ripe crop, stand on the bed, then press [I] and choose Plant now within 15 seconds.',
		tips: 'Harvesting restores up to 18 health. Roots and stems change with the crop. A second visitor sees your choice and can return for the next harvest.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.-12.18&weather=clear&season=summer&roots=1&find=garden'
	},
	{
		key: 'orchard',
		title: 'Wild Orchard',
		section: 'Growth',
		photo: 'orchard',
		action: 'Find ripe fruit',
		guide:
			'Follow the tree bearing. Stand close and pick ripe fruit with [F]. Use [B] to preview a different season and inspect the crown.',
		tips: 'Fruit returns after 65 seconds in healthy conditions. A preview changes the leaves you see. Shared fruit, snow and burn scars still follow the world clock.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.-16.16&weather=live&find=tree'
	},
	{
		key: 'storm',
		title: 'Storm Road',
		section: 'Sky & fire',
		photo: 'storm',
		action: 'Look into the storm',
		guide:
			'Press [V] and look up. In [B], open Sky & sea and Shape clouds. Try a different wind direction, spacing or cloud height.',
		tips: 'A travelling front draws debris into its vortex. This scene previews a storm. For an active one, open the atlas storm layer and choose Find a lookout.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.-3.1&weather=front&clouds=anvil&hour=14.2&find=storm',
		extra: [
			'Author a sunset',
			'/mobpit/webgpu/?world=habitats&zone=pit.6.8&weather=fair&hour=16.94&toward=north&clouds=spiral&cloudProfile=96,640,1.18,0.94,0.7&controls=1'
		]
	},
	{
		key: 'burn',
		title: 'Find dry fuel',
		section: 'Sky & fire',
		photo: 'cinder',
		action: 'Track a wildfire',
		guide:
			'On the map choose Find dry fuel. Select Enter room after a successful survey. Follow the bearing, aim in [V] and fire with [R]. Approach and douse with [F].',
		tips: 'Wind can carry embers across the boundary. Rain cools the fuel. Open [M] to distinguish active fires from burn scars, then return to follow the recovery.',
		href: '/#map/-88/-94/tree'
	},
	{
		key: 'forge',
		title: 'Ember Foundry',
		section: 'Workshop',
		photo: 'forge',
		action: 'Make and launch a rocket',
		guide:
			'Stand at the smithy. Follow each [F] prompt to heat and pour the steel. Wait for the hammer cycle, weld the fins and launch.',
		tips: 'The crucible empties as the mould fills. Watch the weld advance and the exhaust spread after launch. Other players can see each stage.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.4.-17&weather=fair&hour=16.93&find=smithy',
		extra: ['Walk the molten ravine', '/mobpit/webgpu/?world=habitats&zone=pit.-6.0&weather=fair&hour=17.45&find=vent']
	},
	{
		key: 'town',
		title: 'Market Street',
		section: 'Workshop',
		photo: 'market',
		action: 'Explore a settlement',
		guide:
			'Follow the paving to a house. Look for raised thresholds, angled braces and views through the glass. Change the sun with [Y].',
		tips: 'Foundations sit on dry ground. Paths turn to meet doors and accessible banks. Regional wood, stone and planting change from one settlement to another.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.-18.10&weather=clear&hour=16.5&toward=south',
		extra: ['See the Blue House in rain', '/mobpit/webgpu/?world=habitats&zone=pit.7.3&weather=rain&hour=16.25&find=home']
	},
	{
		key: 'coppercross',
		title: 'Coppercross',
		section: 'Workshop',
		photo: 'coppercross',
		action: 'Walk the market',
		guide:
			'Walk north to the red car. Press [F] beside it, accelerate with [W] and steer with [A] and [D]. Brake with Space, then press [F] to park. Open [M] to find the other six rides.',
		tips: 'Look for the gold compass on the guild hall. Climb the left stairs, cross the gallery and turn right. Circle the railing at each landing. Try V for first person. On foot, fire R at a wall and strike up close with Space to open a new entrance.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.20.-60&weather=clear&season=summer&hour=16.5&toward=north',
		extra: ['Visit at dusk', '/mobpit/webgpu/?world=habitats&zone=pit.20.-60&weather=clear&season=summer&hour=17.28&toward=north']
	},
	{
		key: 'image',
		title: 'Reference house',
		section: 'Workshop',
		photo: 'town',
		action: 'Build from an image',
		guide:
			'Open [B] → Land. Try Landscape materials from an image. Then choose Build from a reference image and select a front view. If a draft appears, use Apply building.',
		tips: 'Use Mark house to find a dry site, or start on Market Street. Export a textured GLB or restore the previous design. Your image stays local. The generator supplies the unseen sides.',
		href: '/mobpit/webgpu/?world=habitats&zone=pit.-11.-12&weather=clear&hour=14.8&controls=1&panel=land',
		extra: [
			'Start on Market Street',
			'/mobpit/webgpu/?world=habitats&zone=pit.-18.10&weather=clear&hour=16.5&controls=1&panel=land'
		]
	}
];
