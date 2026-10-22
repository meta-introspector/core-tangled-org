export const dropIndex = (centers: readonly number[], draggedCenter: number): number => {
	let best = 0;
	for (let index = 1; index < centers.length; index++) {
		if (Math.abs(centers[index] - draggedCenter) < Math.abs(centers[best] - draggedCenter)) {
			best = index;
		}
	}
	return best;
};

// neighbours slide one step to open the slot the dragged card is heading for
export const shiftFor = (index: number, from: number, to: number, step: number): number => {
	if (index === from) return 0;
	if (from < to && index > from && index <= to) return -step;
	if (from > to && index < from && index >= to) return step;
	return 0;
};
