/**
 * The row a menu key moves focus to among `count` enabled rows, or null when the key does not
 * move it. Up and Down wrap around, as in native menus.
 */
export function menuKeyTarget(key: string, current: number, count: number): number | null {
	if (count === 0) return null;
	switch (key) {
		case 'ArrowDown':
			return (current + 1) % count;
		case 'ArrowUp':
			return current <= 0 ? count - 1 : current - 1;
		case 'Home':
			return 0;
		case 'End':
			return count - 1;
		default:
			return null;
	}
}
