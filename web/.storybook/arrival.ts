import { expect, waitFor, within } from "storybook/test";

interface Arrival {
	button: string;
	item: string;
	edge: string;
}

export const frame = () => new Promise((resolve) => requestAnimationFrame(resolve));

const FRAME_MS = 1000 / 60;

export const expectSteady = (values: number[], times: number[]) => {
	const direction = Math.sign(values.at(-1)! - values[0]!);
	const steps = values.slice(1).map((value, i) => value - values[i]!);
	for (const step of steps) expect(step * direction).toBeGreaterThanOrEqual(-0.5);
	const total = Math.abs(values.at(-1)! - values[0]!);
	const perFrame = steps.map(
		(step, i) => Math.abs(step) / Math.max(1, (times[i + 1]! - times[i]!) / FRAME_MS)
	);
	expect(Math.max(0, ...perFrame)).toBeLessThanOrEqual(Math.max(total * 0.35, 1));
};

export const expectSmoothArrival = async (
	canvasElement: HTMLElement,
	{ button, item, edge }: Arrival
) => {
	const canvas = within(canvasElement);
	const neighbour = canvas.getAllByTestId(edge).at(-1)!;
	await Promise.allSettled([...document.fonts].map((font) => font.load()));
	await waitFor(() =>
		expect(canvas.queryAllByTestId("commentBody").every((body) => body.firstElementChild)).toBe(
			true
		)
	);
	const frames: { at: number; height: number; top: number; edge: number }[] = [];
	canvas.getByRole("button", { name: button }).click();
	const start = performance.now();
	while (performance.now() - start < 600) {
		await frame();
		const node = canvas.queryByText(/fresh comment number 1,/i)?.closest(item);
		if (!node) continue;
		const rect = node.getBoundingClientRect();
		frames.push({
			at: performance.now(),
			height: rect.height,
			top: rect.top,
			edge: neighbour.getBoundingClientRect().top
		});
	}
	expect(frames.length).toBeGreaterThan(10);
	expect(frames[0]!.height).toBeLessThan(frames.at(-1)!.height / 2);
	for (const key of ["height", "top", "edge"] as const) {
		expectSteady(
			frames.map((f) => f[key]),
			frames.map((f) => f.at)
		);
	}
};
