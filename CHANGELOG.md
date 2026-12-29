### What's changed in v5.16.0

* feat(game): open Coppercross from the map and improve driving, traffic and city damage (#582) (by @patrickleet)

  * game: reach Coppercross from the signed-in pit and track its market on the compass

  Keep named destinations through sign-in and use a north-up bearing for overland travel. Cover the round trip with a saved player.

  [[tasks/coppercross-streets]]

  * game: keep the car and camera moving smoothly through delayed admissions

  Cover the remaining interval between repeated inputs when the replay queue nearly fills. Base rendered velocity on that motion so neither the driver nor the chase camera overshoots.

  [[tasks/coppercross-streets]]

  * game: run rideable taxis and simulate suspension, tire and body damage in Coppercross

  [[tasks/coppercross-streets]]

  * game: preserve physical wheel tracks across visits without remeshing the ground

  [[tasks/coppercross-streets]]

  * game: let players climb, hit and clear fallen city masonry

  [[tasks/coppercross-streets]]

  * game: keep the seats and glass visible when parking a vehicle

  [[tasks/coppercross-streets]]

  * game: give Coppercross districts their own rooflines, window boxes and working guild clocks

  [[tasks/coppercross-streets]]

  * game: pace the last few repeat inputs through slower room transfers

  [[tasks/coppercross-streets]]

  * game: let players visit Coppercross and return from the map

  [[tasks/coppercross-streets]]

  * game: look down adjoining lanes before turning a taxi through a crossing

  [[tasks/coppercross-streets]]

  * test(game): catch stopped frames and stationary cars during slow room transfers

  [[tasks/coppercross-streets]]

  * game: keep city clock and taxi messages independent of companions

  Use the town lighting header for the solar hour and a distinct room message for approaching vehicles. Leave the portrait span and kill settlement identifiers available to the queued companion update.

  [[tasks/coppercross-streets]]

  * test(game): board the next stopped taxi and check signed rejoin from the grid

  Walk around a cab yielding at the crossing. Wait for the next boarding prompt so the taxi cannot leave just before the interaction. Verify Bob keeps his position across grid, Babylon and terrain while avoiding one costly repeat draw on software WebGPU.

  [[tasks/coppercross-streets]]

  * game: keep cars moving after late turns and settle parked trucks after blasts

  Start the repeat on the next tick after a steering change when a slot is available. Keep the last four inputs for controls. Clear old tyre contacts on room changes and account for compressed wheel tracks when the ground moves.

  [[tasks/coppercross-streets]]

  * game: keep the entrance trip through sign-in and fit the map on short displays

  Retain either named city destination when a session expires. Discard guest overrides. Keep the passage diagrams and map side by side below the travel controls in landscape.

  [[tasks/coppercross-streets]]

  * game: keep enough motion to straighten the car during a slow handoff

  At 82 pending inputs, turning and releasing could use four steps almost immediately. Ease off repeated commands sooner near the replay limit. Check both a tap and a long turn at every tick of a twelve-second transfer.

  [[tasks/coppercross-streets]]


See full diff: [v5.15.1...v5.16.0](https://github.com/hops-ops/distributed/compare/v5.15.1...v5.16.0)
