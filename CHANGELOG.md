### What's changed in v5.13.1

* fix(game): close zone sockets with codes celld accepts (#549) (by @patrickleet)

  * fix(game): let a player in whose room is slow to wake

  A room refused each socket whose join took over five seconds with "no
  Hello in time", although the Hello was there and the room itself was slow.
  To a client an Error is final: the page stayed on "Loading your Crawler
  cell" for good. Under load 30 of 720 joins ended like that, now none.

  The deadline is for the Hello to come, not for the answer, and a socket
  that stays silent is closed without an Error, as the native driver does.
  The client then tries again. celld refuses to send close code 1008, so the
  socket had stayed open before.

  [[tasks/mobpit-materials]]

  * fix(game): close zone sockets with codes celld accepts

  celld (0.6.2 and 0.6.3) lets a zone close a socket only with 1000 or
  3000-4999, and with a reason of at most 123 bytes. The zone host used 1012,
  1008 and 1003 and dropped the error, so a refused, flooding or text-sending
  client kept its socket, and a player whose room was replaced by a new
  deployment hung for good.

  - `protocol::close` (`GameCloseCode` in the SDK) names the codes: 4000
    DROPPED, 4008 REFUSED, 4012 RESTARTED. The native driver sends them too.
  - The SDK rejoins at once with a fresh ticket on 4012 and on celld's own 1012.
  - A close celld refuses is logged.
  - The SDK closed with 1002 after an unreadable message, which browsers
    refuse as well: it stayed on a dead mirror. It now drops with 4000.
  - After joining, an unreadable or second Hello message is answered and
    spends a token, as PROTOCOL.md says and the native driver does; the
    close, now working, would have thrown such a player out.
  - A client that left while its Hello was waking the zone joined it all the
    same and kept it awake for good. It is now dropped like any lost player.

  Implements [[tasks/game-zone-close-codes]]


See full diff: [v5.13.0...v5.13.1](https://github.com/hops-ops/distributed/compare/v5.13.0...v5.13.1)
