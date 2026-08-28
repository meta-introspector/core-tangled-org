// pierre hands us the hovered row element from inside its shadow root, so the
// chip is one floating node in the light dom rather than a decoration per line.

export class BlameHover {
	line = $state<number | undefined>(undefined);
	top = $state(0);
	height = $state(0);
	right = $state(0);

	#wrapper: () => HTMLElement | undefined;
	#row: HTMLElement | undefined;
	#timer: ReturnType<typeof setTimeout> | undefined;

	constructor(wrapper: () => HTMLElement | undefined) {
		this.#wrapper = wrapper;
	}

	enter(line: number, row: HTMLElement) {
		clearTimeout(this.#timer);
		this.#row = row;
		this.line = line;
		this.measure();
	}

	// the pointer leaving the row may only mean it reached the chip, so give it
	// a moment to arrive before the chip goes away
	leave() {
		clearTimeout(this.#timer);
		this.#timer = setTimeout(() => this.hide(), 120);
	}

	keep() {
		clearTimeout(this.#timer);
	}

	hide() {
		clearTimeout(this.#timer);
		this.#row = undefined;
		this.line = undefined;
	}

	measure() {
		const wrapper = this.#wrapper();
		const row = this.#row;
		if (!wrapper || !row) return;
		const box = wrapper.getBoundingClientRect();
		const rect = row.getBoundingClientRect();
		this.top = rect.top - box.top;
		this.height = rect.height;
		// a line wider than the view puts its right edge off screen, pin to the
		// scroll port instead
		this.right = Math.max(0, box.right - rect.right);
	}
}
