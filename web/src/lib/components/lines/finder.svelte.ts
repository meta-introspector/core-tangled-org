import { tick } from "svelte";
import { wrapIndex } from "#lib/components/lines/search.ts";
import { isMac } from "#lib/components/ui/keyLabels.ts";

export class Finder<Match> {
	open = $state(false);
	input = $state<HTMLInputElement>();
	#query = $state("");
	#index = $state(0);
	#find: (query: string) => Match[];

	constructor(find: (query: string) => Match[]) {
		this.#find = find;
	}

	get query(): string {
		return this.#query;
	}

	set query(value: string) {
		this.#query = value;
		this.#index = 0;
	}

	readonly matches = $derived.by(() => (this.open ? this.#find(this.#query) : []));

	readonly current = $derived(
		this.matches.length === 0 ? -1 : Math.min(this.#index, this.matches.length - 1)
	);

	readonly match = $derived(this.current === -1 ? undefined : this.matches[this.current]);

	step(delta: number): void {
		this.#index = wrapIndex(this.current + delta, this.matches.length);
	}

	show(): void {
		this.open = true;
		void tick().then(() => {
			this.input?.focus();
			this.input?.select();
		});
	}

	close(): void {
		this.open = false;
		this.query = "";
	}

	onkeydown = (event: KeyboardEvent): void => {
		if (event.key === "Escape" && this.open && !event.defaultPrevented) {
			event.preventDefault();
			this.close();
			return;
		}
		const mac = isMac();
		const mod = mac ? event.metaKey : event.ctrlKey;
		const other = mac ? event.ctrlKey : event.metaKey;
		if (!mod || other || event.altKey || event.shiftKey) return;
		if (event.key.toLowerCase() !== "f") return;
		if (this.open && this.input && document.activeElement === this.input) return;
		event.preventDefault();
		this.show();
	};
}
