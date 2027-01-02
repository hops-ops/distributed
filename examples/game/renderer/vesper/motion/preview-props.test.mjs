import assert from 'node:assert/strict'
import test from 'node:test'
import { propFor } from './preview-props.mjs'

test('match equipment across clip libraries and leave unarmed poses alone', () => {
  for (const [id, expected] of [
    ['mesh2:sword-attack-rm', 'Sword'],
    ['mesh_old:Sword_Idle', 'Sword'],
    ['mesh2:defend', 'Shield'],
    ['mesh_old:Idle_Shield_Loop', 'Shield'],
    ['mesh2:dual-wield-cross-slash', 'Twin swords'],
    ['mesh2:rifle-fire', 'Rifle'],
    ['mesh_old:Pistol_Aim_Down', 'Pistol'],
    ['mesh2:climb-ladder', 'Ladder'],
    ['mesh2:tightrope-walk', 'Balance beam'],
    ['accad:Female1_B19_WalkToPickUpBox', 'Crate'],
    ['accad:Male2_E1_JabLeft', null],
    ['mesh2:punch-jab', null],
    ['mesh2:bow', null]
  ]) {
    assert.equal(propFor({ id, pack: id.split(':')[0], samples: 42 }), expected, id)
  }
})

test('use the original source for bank clips and skip unavailable studies', () => {
  const row = { bank: true, original: ['mesh2:idle-sword'], id: 'bank:Guard', pack: 'mesh2', samples: 50 }
  assert.equal(propFor(row), 'Sword')
  for (const skip of [{ samples: 0 }, { rightsHold: true }, { check: 'range' }]) {
    assert.equal(propFor({ ...row, ...skip }), null)
  }
})

test('an unarmed use of defend leaves the shield off', () => {
  const defend = { id: 'mesh2:defend', pack: 'mesh2', samples: 42 }
  assert.equal(propFor({ ...defend, unarmed: true }), null)
  assert.equal(propFor(defend), 'Shield')
})
