import { equal } from 'node:assert/strict';
import { test } from 'node:test';
import { games, type Game } from './arcadeGames';

function run(game: Game, frames: number) {
  const held = new Set<string>();
  for (let i = 0; i < frames; i++) {
    if (game.advance(1 / 60, held)) return true;
  }
  return false;
}

test('Star Guard shoots down the first drone and loses on a breach', () => {
  const game = games[0].create();
  game.press(' ');
  equal(run(game, 40), false);
  equal(game.score, 1);
  equal(run(game, 320), true);
});

test('Snake ignores a reversal, eats, and can turn away from the wall', () => {
  const game = games[1].create();
  game.press('ArrowLeft');
  equal(run(game, 105), false);
  equal(game.score, 1);
  game.press('ArrowUp');
  equal(run(game, 40), false);
  equal(run(game, 40), true);
});

test('Disk Forge moves the target after a hit', () => {
  const game = games[2].create();
  equal(run(game, 85), false);
  game.press(' ');
  equal(game.score, 1);
  game.press(' ');
  equal(run(game, 1), true);
});
