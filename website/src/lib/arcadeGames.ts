export const ice = '#91e9ff';
export const amber = '#ffce7a';
const mint = '#94ffcb';

export interface Game {
  readonly score: number;
  press(key: string): void;
  advance(dt: number, held: Set<string>): boolean;
  draw(ctx: CanvasRenderingContext2D): void;
}

export const games = [
  { name: 'Star Guard', help: 'SPACE TO FIRE', create: starGuard },
  { name: 'Snake', help: 'ARROWS TO TURN', create: snake },
  { name: 'Disk Forge', help: 'SPACE ON GOLD', create: diskForge },
];

function starGuard(): Game {
  let x = 73;
  let score = 0;
  let cooldown = 0;
  let spawn = 0.9;
  let time = 0;
  const shots: { x: number; y: number }[] = [];
  const drones = [{ x: 73, y: 9 }];
  function fire() {
    if (cooldown > 0) return;
    shots.push({ x, y: 68 });
    cooldown = 0.19;
  }
  return {
    get score() { return score; },
    press(key) {
      if (key === ' ') fire();
      if (key === 'ArrowLeft') x = Math.max(10, x - 4);
      if (key === 'ArrowRight') x = Math.min(136, x + 4);
    },
    advance(dt, held) {
      time += dt;
      const direction = Number(held.has('ArrowRight')) - Number(held.has('ArrowLeft'));
      x = Math.max(10, Math.min(136, x + direction * 105 * dt));
      cooldown -= dt;
      if (held.has(' ')) fire();
      spawn -= dt;
      if (spawn <= 0) {
        drones.push({ x: 13 + Math.random() * 120, y: 9 });
        spawn = Math.max(.46, 1 - score * .025);
      }
      for (const shot of shots) shot.y -= dt * 126;
      while (shots.length && shots[0].y < 2) shots.shift();
      for (const drone of drones) {
        drone.y += dt * Math.min(35, 14 + score * .6);
        const hit = shots.findIndex(s => Math.abs(s.x - drone.x) < 7 && Math.abs(s.y - drone.y) < 6);
        if (hit >= 0) {
          shots.splice(hit, 1);
          drones.splice(drones.indexOf(drone), 1);
          score++;
          break;
        }
        if (drone.y >= 69) return true;
      }
      return false;
    },
    draw(ctx) {
      ctx.fillStyle = '#54768c';
      for (let i = 0; i < 18; i++) ctx.fillRect(6 + i * 47 % 134, 6 + (i * 23 + time * 9) % 70, 1, 1);
      ctx.fillStyle = amber;
      for (const drone of drones) {
        const dx = Math.round(drone.x), dy = Math.round(drone.y);
        ctx.fillRect(dx - 6, dy - 2, 12, 4);
        ctx.fillRect(dx - 3, dy - 4, 6, 8);
        ctx.clearRect(dx - 2, dy - 1, 4, 2);
      }
      ctx.fillStyle = mint;
      for (const shot of shots) ctx.fillRect(Math.round(shot.x) - 1, Math.round(shot.y), 2, 5);
      ctx.fillStyle = ice;
      ctx.fillRect(Math.round(x) - 7, 73, 14, 3);
      ctx.fillRect(Math.round(x) - 2, 68, 4, 7);
    },
  };
}

function snake(): Game {
  const cols = 22, rows = 12;
  const body = [137, 136, 135];
  let food = 146;
  let direction = 1, next = 1, elapsed = 0;
  const turns = new Map([['ArrowUp', -cols], ['ArrowDown', cols], ['ArrowLeft', -1], ['ArrowRight', 1]]);
  return {
    get score() { return body.length - 3; },
    press(key) {
      const turn = turns.get(key);
      if (turn && turn !== -direction) next = turn;
    },
    advance(dt) {
      elapsed += dt;
      const speed = Math.max(.08, .19 - this.score * .006);
      if (elapsed < speed) return false;
      elapsed -= speed;
      direction = next;
      const head = body[0] + direction;
      if (head < 0 || head >= rows * cols || Math.abs(head % cols - body[0] % cols) > 1) return true;
      if (head !== food) body.pop();
      if (body.includes(head)) return true;
      body.unshift(head);
      if (head === food) {
        const open = Array.from({ length: rows * cols }, (_, i) => i).filter(i => !body.includes(i));
        if (!open.length) return true;
        food = open[Math.floor(Math.random() * open.length)];
      }
      return false;
    },
    draw(ctx) {
      ctx.strokeStyle = '#426470';
      ctx.strokeRect(5.5, 4.5, 135, 75);
      function cell(id: number, color: string) {
        ctx.fillStyle = color;
        ctx.fillRect(7 + id % cols * 6, 6 + Math.floor(id / cols) * 6, 5, 5);
      }
      body.forEach((id, i) => cell(id, i ? ice : mint));
      cell(food, amber);
    },
  };
}

function diskForge(): Game {
  const circle = 2 * Math.PI;
  let angle = 0, target = Math.PI, score = 0, missed = false;
  const tolerance = () => Math.max(.32, .65 - score * .025);
  return {
    get score() { return score; },
    press(key) {
      if (key !== ' ') return;
      if (Math.cos(angle - target) < Math.cos(tolerance())) {
        missed = true;
        return;
      }
      score++;
      target = angle + Math.PI * (.6 + Math.random() * .8);
    },
    advance(dt) {
      angle += dt * (score % 2 ? -1 : 1) * Math.min(5, 2.2 + score * .18);
      return missed;
    },
    draw(ctx) {
      function arc(radius: number, color: string, start = 0, end = circle) {
        ctx.beginPath();
        ctx.strokeStyle = color;
        ctx.lineWidth = 5;
        ctx.arc(73, 42, radius, start, end);
        ctx.stroke();
      }
      for (let i = 0; i < 3; i++) arc(33 - i * 10, i < score % 3 ? mint : '#315161');
      const radius = 33 - score % 3 * 10;
      arc(radius, amber, target - tolerance(), target + tolerance());
      ctx.fillStyle = ice;
      ctx.fillRect(70 + Math.cos(angle) * radius, 39 + Math.sin(angle) * radius, 6, 6);
    },
  };
}
