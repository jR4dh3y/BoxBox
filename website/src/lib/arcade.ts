import { amber, ice, games, type Game } from './arcadeGames';
import { bindCaddies } from './driveCaddies';

type State =
  | { phase: 'idle' | 'menu' | 'loading' }
  | { phase: 'playing' | 'paused'; game: Game }
  | { phase: 'over' };

export function bindArcade(machine: HTMLElement, wake: () => void) {
  const screen = machine.querySelector<HTMLElement>('.screen')!;
  const status = screen.querySelector('[data-score]')!;
  const counter = machine.querySelector('[data-points]')!;
  const ctx = screen.querySelector('canvas')!.getContext('2d')!;
  let state: State = { phase: 'idle' };
  let selected = 0;
  let frame = 0;
  const held = new Set<string>();

  const caddies = bindCaddies(machine, event => {
    if (event.type === 'preview') {
      if (state.phase === 'loading' && caddies.offering()) preview(event.disk);
    } else if (event.type === 'offer') {
      if (state.phase === 'paused') return;
      if (event.visible) promptDisk(null);
      else if (caddies.isOpen()) promptDisk(event.disk);
      else close();
    } else if (event.type === 'open') {
      promptDisk(event.disk);
    } else if (event.disk !== null) {
      menu(event.disk);
    } else {
      close();
    }
  });

  function label(text: string, y: number, size: number, color = ice) {
    ctx.fillStyle = color;
    ctx.font = `bold ${size}px monospace`;
    ctx.textAlign = 'center';
    ctx.fillText(text, 73, y);
  }

  function showScore(score: number) {
    const digits = String(score).padStart(3, '0');
    if (counter.textContent !== digits) counter.textContent = digits;
  }

  function close() {
    if (state.phase === 'idle') return;
    held.clear();
    cancelAnimationFrame(frame);
    state = { phase: 'idle' };
    delete machine.dataset.game;
    ctx.clearRect(0, 0, 146, 84);
    status.textContent = '';
    showScore(0);
    caddies.highlight(null);
  }

  function preview(disk: number | null) {
    ctx.clearRect(0, 0, 146, 84);
    label(disk === null ? 'PICK A DISK' : games[disk].name.toUpperCase(), 35, 18);
    label('DRAG OR CLICK', 57, 13, amber);
  }

  function promptDisk(disk: number | null) {
    close();
    wake();
    state = { phase: 'loading' };
    machine.dataset.game = 'loading';
    if (disk === null) {
      if (caddies.offering()) {
        preview(null);
        status.textContent = 'Choose a disk to put in a tray.';
      } else {
        label('ASK THE', 33, 16, amber);
        label('RACCOON', 58, 21);
        status.textContent = 'Activate the raccoon to see the game disks.';
      }
    } else {
      label(games[disk].name.toUpperCase(), 35, 19);
      label('PUSH TRAY IN', 57, 14, amber);
      status.textContent = 'Push the tray in to play ' + games[disk].name;
    }
  }

  function menu(index: number) {
    selected = index;
    held.clear();
    cancelAnimationFrame(frame);
    wake();
    state = { phase: 'menu' };
    machine.dataset.game = 'menu';
    screen.focus({ preventScroll: true });
    showScore(0);
    caddies.highlight(selected);
    ctx.clearRect(0, 0, 146, 84);
    label(games[selected].name.toUpperCase(), 29, 19);
    label(games[selected].help, 49, 12);
    label('ENTER TO PLAY', 69, 12, amber);
    status.textContent = games[selected].name + '. ' + games[selected].help + '. Enter to play.';
  }

  function pause() {
    if (state.phase !== 'playing') {
      if (state.phase !== 'paused' && !caddies.isOpen() && !caddies.offering()) close();
      return;
    }
    held.clear();
    cancelAnimationFrame(frame);
    state = { phase: 'paused', game: state.game };
    machine.dataset.game = 'paused';
    ctx.clearRect(0, 0, 146, 84);
    label('PAUSED', 36, 21, amber);
    label('ENTER RESUME', 59, 14);
    status.textContent = 'Paused. Enter to resume.';
  }

  function start(game: Game) {
    caddies.retract();
    state = { phase: 'playing', game };
    machine.dataset.game = 'playing';
    status.textContent = games[selected].help;
    let last = performance.now();
    function tick(now: number) {
      const dt = Math.min(0.033, Math.max(0, now - last) / 1000);
      last = now;
      ctx.clearRect(0, 0, 146, 84);
      const over = game.advance(dt, held);
      showScore(game.score);
      if (over) {
        held.clear();
        state = { phase: 'over' };
        machine.dataset.game = 'over';
        label('GAME OVER', 29, 21, amber);
        label('ENTER RETRY', 51, 14);
        label('ESC EXIT', 70, 13);
        status.textContent = `Score ${game.score}. Enter to retry or arrows to change game.`;
        return;
      }
      game.draw(ctx);
      frame = requestAnimationFrame(tick);
    }
    tick(last);
  }

  function browse() {
    caddies.dismiss();
    if (state.phase !== 'idle') return;
    const installed = caddies.installed();
    if (!installed.length) promptDisk(null);
    else menu(installed.includes(selected) ? selected : installed[0]);
  }
  screen.onfocus = screen.onclick = browse;
  screen.onblur = pause;
  screen.onkeyup = event => held.delete(event.key);
  window.addEventListener('blur', pause);
  screen.onkeydown = event => {
    if (event.altKey || event.ctrlKey || event.metaKey) return;
    const key = event.key;
    if (!['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', 'Enter', ' '].includes(key)) return;
    event.preventDefault();
    if (event.repeat) return;
    if (state.phase === 'loading' || state.phase === 'idle') {
      if (key === 'Enter' && caddies.isOpen()) caddies.close();
      else if (state.phase === 'idle') browse();
    } else if (state.phase === 'playing') {
      held.add(key);
      state.game.press(key);
    } else if (key === 'Enter') {
      start(state.phase === 'paused' ? state.game : games[selected].create());
    } else if (key.startsWith('Arrow') && state.phase !== 'paused') {
      const delta = key === 'ArrowLeft' || key === 'ArrowUp' ? -1 : 1;
      const installed = caddies.installed();
      menu(installed[(installed.indexOf(selected) + delta + installed.length) % installed.length]);
    }
  };
  machine.addEventListener('keydown', event => {
    if (event.key !== 'Escape' || caddies.dismiss()) return;
    if (caddies.isOpen()) caddies.close();
    else close();
  });
  return () => {
    caddies.retract();
    close();
  };
}
