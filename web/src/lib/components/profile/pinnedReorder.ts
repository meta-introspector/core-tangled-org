export interface Slot {
	left: number;
	top: number;
	width: number;
	height: number;
}

export const dropIndex = (slots: readonly Slot[], x: number, y: number): number => {
	const distance = (slot: Slot) =>
		Math.hypot(slot.left + slot.width / 2 - x, slot.top + slot.height / 2 - y);
	let best = 0;
	for (let index = 1; index < slots.length; index++) {
		if (distance(slots[index]) < distance(slots[best])) best = index;
	}
	return best;
};

// a passed card slides into its neighbour's slot, so it works for a column and a grid alike
export const shiftFor = (
	index: number,
	from: number,
	to: number,
	slots: readonly Slot[]
): { x: number; y: number } => {
	const later = from < to && index > from && index <= to;
	const earlier = from > to && index < from && index >= to;
	if (!later && !earlier) return { x: 0, y: 0 };
	const target = slots[later ? index - 1 : index + 1];
	return { x: target.left - slots[index].left, y: target.top - slots[index].top };
};
