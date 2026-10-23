export const dropIndex = (centers: readonly number[], draggedCenter: number): number => {
	let best = 0;
	for (let index = 1; index < centers.length; index++) {
		if (Math.abs(centers[index] - draggedCenter) < Math.abs(centers[best] - draggedCenter)) {
			best = index;
		}
	}
	return best;
};

export interface Slot {
	top: number;
	height: number;
}

// neighbours slide by the dragged card's own height plus the gap, whatever their heights
export const shiftFor = (
	index: number,
	from: number,
	to: number,
	slots: readonly Slot[]
): number => {
	if (index === from) return 0;
	const gap = slots.length > 1 ? slots[1].top - (slots[0].top + slots[0].height) : 0;
	const size = slots[from].height + gap;
	if (from < to && index > from && index <= to) return -size;
	if (from > to && index < from && index >= to) return size;
	return 0;
};
