import { games } from './arcadeGames';

type TrayChange =
  | { type: 'open' | 'closed'; disk: number | null }
  | { type: 'preview'; disk: number | null }
  | { type: 'offer'; visible: boolean; disk: number | null };

function drag(button: HTMLButtonElement, begin: (down: PointerEvent) => {
  move: (event: PointerEvent) => void;
  end: (cancelled: boolean) => void;
}, click: () => void) {
  let moved = false;
  button.onpointerdown = down => {
    if (!down.isPrimary || down.button !== 0) return;
    moved = false;
    const gesture = begin(down);
    const cancel = () => finish(true);
    const escape = (event: KeyboardEvent) => {
      if (event.key === 'Escape') cancel();
    };
    function finish(cancelled: boolean) {
      window.removeEventListener('blur', cancel);
      window.removeEventListener('keydown', escape);
      button.onpointermove = button.onpointerup = button.onpointercancel = button.onlostpointercapture = null;
      if (button.hasPointerCapture(down.pointerId)) button.releasePointerCapture(down.pointerId);
      if (moved) gesture.end(cancelled);
      if (cancelled) moved = true;
    }
    window.addEventListener('blur', cancel);
    window.addEventListener('keydown', escape);
    button.setPointerCapture(down.pointerId);
    button.onpointermove = event => {
      if (event.pointerId !== down.pointerId) return;
      if (!(event.buttons & 1)) return cancel();
      if (!moved && Math.hypot(event.clientX - down.clientX, event.clientY - down.clientY) < 4) return;
      moved = true;
      gesture.move(event);
    };
    button.onpointerup = button.onpointercancel = button.onlostpointercapture = event => {
      if (event.pointerId !== down.pointerId) return;
      finish(event.type !== 'pointerup');
    };
  };
  button.onclick = event => {
    if (!moved || event.detail === 0) click();
  };
}

export function bindCaddies(machine: HTMLElement, change: (event: TrayChange) => void) {
  const raccoon = machine.querySelector<HTMLButtonElement>('.raccoon')!;
  const supply = machine.querySelector<HTMLElement>('.supply')!;
  const deck = supply.querySelector<HTMLElement>('.deck')!;
  const disks = Array.from(machine.querySelectorAll<HTMLButtonElement>('.disk'));
  const holders = disks.map(disk => disk.parentElement!);
  type Slot = {
    slot: HTMLElement;
    face: HTMLButtonElement;
    tray: HTMLElement;
    rails: HTMLElement;
    disk: number | null;
  };
  const slots: Slot[] = Array.from(machine.querySelectorAll<HTMLElement>('.slot'), slot => ({
    slot,
    face: slot.querySelector<HTMLButtonElement>('.bay')!,
    tray: slot.querySelector<HTMLElement>('.tray')!,
    rails: slot.querySelector<HTMLElement>('.rails')!,
    disk: null,
  }));
  let open: Slot | null = null;
  let flight: Animation | undefined;

  function fan() {
    const held = holders.filter(holder => holder.firstElementChild && !holder.hasAttribute('data-dragging'));
    if (!held.length) return;
    const front = held.length === 3 ? held[1] : held.find(holder => holder.dataset.place === 'front') ?? held[held.length - 1];
    front.dataset.place = 'front';
    const sides = held.filter(holder => holder !== front);
    if (sides.length === 2) {
      sides[0].dataset.place = 'left';
      sides[1].dataset.place = 'right';
    } else if (sides.length && sides[0].dataset.place !== 'right') {
      sides[0].dataset.place = 'left';
    }
  }

  function offer(visible: boolean) {
    if (visible) fan();
    supply.inert = !visible;
    raccoon.setAttribute('aria-expanded', String(visible));
    raccoon.title = visible ? 'Hide game disks' : 'Show game disks';
    raccoon.setAttribute('aria-label', raccoon.title);
  }
  function toggleOffer() {
    offer(supply.inert);
    change({ type: 'offer', visible: !supply.inert, disk: open?.disk ?? null });
  }
  raccoon.onclick = toggleOffer;

  function render() {
    raccoon.disabled = !supply.querySelector('.holder .disk');
    if (raccoon.disabled) {
      raccoon.title = 'All disks installed';
      raccoon.setAttribute('aria-label', raccoon.title);
    }
    for (const bay of slots) {
      const extended = bay === open;
      const disk = bay.disk === null ? 'empty' : games[bay.disk].name;
      bay.face.setAttribute('aria-expanded', String(extended));
      bay.face.setAttribute('aria-label', `${bay.face.dataset.position} drive bay, ${disk}`);
      bay.face.title = extended ? 'Push tray in' : `Pull out tray · ${disk}`;
      bay.tray.inert = !extended;
    }
  }

  function extend(bay: Slot | null) {
    if (bay === open) return;
    flight?.cancel();
    if (!bay) offer(false);
    const previous = open;
    open = bay;
    render();
    if (bay) change({ type: 'open', disk: bay.disk });
    else change({ type: 'closed', disk: previous?.disk ?? null });
  }

  for (const bay of slots) {
    drag(bay.face, down => {
      const reach = bay.tray.getBoundingClientRect().height;
      const face = bay.face.getBoundingClientRect();
      const slot = bay.slot.getBoundingClientRect();
      // A pull can start while the tray is still sliding into place.
      const initial = (face.top - slot.top + (face.height - slot.height) / 2) / reach;
      let pull = initial;
      return {
        move(event) {
          flight?.cancel();
          pull = Math.max(0, Math.min(1, initial + (event.clientY - down.clientY) / reach));
          bay.slot.toggleAttribute('data-pulling', true);
          bay.slot.style.setProperty('--pull', String(pull));
        },
        end(cancelled) {
          bay.slot.removeAttribute('data-pulling');
          bay.slot.style.removeProperty('--pull');
          if (cancelled) return;
          if (pull >= .5) extend(bay);
          else if (open === bay) extend(null);
        },
      };
    }, () => extend(open === bay ? null : bay));
  }

  // The loose disk travels above the case, outside the tray's clipping plane.
  function handoff(disk: HTMLButtonElement, tray: HTMLElement) {
    if (matchMedia('(prefers-reduced-motion: reduce)').matches) return;
    const copy = disk.cloneNode(true);
    if (!(copy instanceof HTMLElement)) return;
    const start = disk.getBoundingClientRect();
    const end = tray.getBoundingClientRect();
    const box = deck.getBoundingClientRect();
    // The rotated disk's bounding box is larger than its actual face.
    const { width, height } = box;
    const x = start.left + start.width / 2;
    const y = start.top + start.height / 2;
    const dx = end.left + end.width / 2 - x;
    const dy = end.top + end.height / 2 - y;
    copy.inert = true;
    copy.classList.add('handoff');
    Object.assign(copy.style, {
      left: x - width / 2 - box.left + 'px', top: y - height / 2 - box.top + 'px',
      width: width + 'px', height: height + 'px',
    });
    const holder = disk.parentElement!;
    const side = holder.dataset.place;
    copy.dataset.place = side;
    deck.append(copy);
    const pose = new DOMMatrixReadOnly(getComputedStyle(holder).transform);
    const rotation = Math.atan2(pose.b, pose.a);
    const dragging = holder.hasAttribute('data-dragging');
    const duration = dragging ? 180 : 440;
    const depth = side === 'front' ? 1 : -1;
    const frames: Keyframe[] = [{ transform: `rotate(${rotation}rad)`, zIndex: dragging ? 3 : depth }];
    if (!dragging) {
      // Slide sideways out of the grip, keeping the drive below the chin.
      const outward = side === 'left' ? -1 : side === 'right' ? 1 : 0;
      const release = `translateX(${outward * width * .8}px) rotate(${rotation}rad)`;
      frames.push({ transform: release, zIndex: depth, offset: .28 }, { transform: release, zIndex: 3, offset: .29 });
    }
    frames.push({ transform: `translate(${dx}px,${dy}px) scale(${end.width * .9 / width},${end.height / height})`, zIndex: 3 });
    flight = copy.animate(frames, { duration, easing: 'ease-in-out' });
    const hide = disk.animate({ opacity: [0, 0] }, duration);
    flight.onfinish = flight.oncancel = () => {
      hide.cancel();
      copy.remove();
    };
  }

  function place(index: number, bay: Slot) {
    const disk = disks[index];
    flight?.cancel();
    const taking = bay.disk === null;
    if (taking) handoff(disk, bay.tray);
    offer(false);
    bay.disk = taking ? index : null;
    (taking ? bay.rails : holders[index]).append(disk);
    disk.title = taking ? `Return ${games[index].name} to the raccoon` : `Take ${games[index].name} from the raccoon`;
    disk.setAttribute('aria-label', disk.title);
    open = bay;
    render();
    bay.face.focus({ preventScroll: true });
    change({ type: 'open', disk: bay.disk });
  }

  disks.forEach((disk, index) => {
    const holder = holders[index];
    const preview = () => change({ type: 'preview', disk: index });
    const clear = () => change({ type: 'preview', disk: null });
    holder.onpointerenter = preview;
    holder.onpointerleave = clear;
    holder.addEventListener('focusin', preview);
    holder.addEventListener('focusout', clear);
    drag(disk, down => {
      const from = slots.find(bay => bay.disk === index);
      // Keep the grabbed disk in its current pose while the others close the gap.
      const pose = getComputedStyle(holder).transform;
      let target: Slot | undefined;
      return {
        move(event) {
          if (from) return;
          holder.style.transform = pose;
          holder.style.translate = `${event.clientX - down.clientX}px ${Math.max(0, event.clientY - down.clientY)}px`;
          if (!holder.hasAttribute('data-dragging')) {
            holder.toggleAttribute('data-dragging', true);
            fan();
          }
          const hit = document.elementFromPoint(event.clientX, event.clientY)?.closest('.slot');
          target = slots.find(bay => bay.slot === hit && bay.disk === null);
          for (const bay of slots) bay.slot.toggleAttribute('data-target', target === bay);
        },
        end(cancelled) {
          target?.slot.removeAttribute('data-target');
          if (target && !cancelled) place(index, target);
          holder.removeAttribute('data-dragging');
          holder.style.removeProperty('translate');
          holder.style.removeProperty('transform');
          if (!supply.inert) fan();
        },
      };
    }, () => {
      const installed = slots.find(bay => bay.disk === index);
      const bay = installed ?? (open?.disk === null ? open : slots.find(bay => bay.disk === null));
      if (bay) place(index, bay);
    });
  });

  return {
    installed: () => slots.flatMap(bay => bay.disk === null || open === bay ? [] : [bay.disk]),
    highlight(index: number | null) {
      for (const bay of slots) bay.face.toggleAttribute('data-active', index !== null && bay.disk === index);
    },
    dismiss() {
      if (supply.inert) return false;
      if (supply.contains(document.activeElement)) raccoon.focus({ preventScroll: true });
      toggleOffer();
      return true;
    },
    isOpen: () => open !== null,
    offering: () => !supply.inert,
    close: () => extend(null),
    retract() {
      offer(false);
      flight?.cancel();
      open = null;
      render();
    },
  };
}
