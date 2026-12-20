import { bayerThreshold } from './footerHalftone';

// A 4 × 4 tile repeats over the glyphs. The ink breaks into dots in
// Bayer order, then the same dots fill in the new letters.
function maskFrame(progress: number): Keyframe {
  const dots: string[] = [];
  for (let y = 0; y < 4; y++) {
    for (let x = 0; x < 4; x++) {
      const radius = Math.min(2.2, 4 * progress - 1.8 * bayerThreshold(x, y));
      if (radius > 0) dots.push(`<circle cx="${3*x + 1.5}" cy="${3*y + 1.5}" r="${radius.toFixed(2)}"/>`);
    }
  }
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12">${dots.join('')}</svg>`;
  return { opacity: 1, maskImage: `url("data:image/svg+xml,${encodeURIComponent(svg)}")` };
}

let frames: Keyframe[] | undefined;

function ditherSwap(outgoing: HTMLElement, incoming: HTMLElement) {
  for (const layer of [outgoing, incoming]) {
    for (const animation of layer.getAnimations()) {
      if (animation.id === 'copy-dither') animation.cancel();
    }
  }
  if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;

  frames ??= Array.from({ length: 13 }, (_, i) => maskFrame(i / 12));
  const timing = { id: 'copy-dither', duration: 150, easing: 'linear' };
  outgoing.animate(frames, { ...timing, direction: 'reverse' });
  incoming.animate(frames, { ...timing, delay: 65, fill: 'backwards' });
}

export function bindCopyFeedback(button: HTMLElement, text: () => string, confirmation: string) {
  const ask = button.querySelector<HTMLElement>('.ask')!;
  const result = button.querySelector<HTMLElement>('.result')!;
  const message = result.querySelector('span')!;
  const status = button.parentElement!.querySelector('[role=status]')!;
  let reset: number;
  button.addEventListener('click', async () => {
    try {
      await navigator.clipboard.writeText(text());
      message.textContent = confirmation;
      button.dispatchEvent(new Event('boxbox:copied', { bubbles: true }));
    } catch {
      message.textContent = 'Copy blocked';
    }

    window.clearTimeout(reset);
    const wasShowing = button.hasAttribute('data-state');
    button.dataset.state = message.textContent === confirmation ? 'copied' : 'error';
    status.textContent = message.textContent;
    if (!wasShowing) ditherSwap(ask, result);
    reset = window.setTimeout(() => {
      status.textContent = '';
      delete button.dataset.state;
      ditherSwap(result, ask);
    }, 2600);
  });
}
