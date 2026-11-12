import { flushSync, mount, unmount } from "svelte";
import { expect, it } from "vitest";
import SkeletonResume from "#fixtures/SkeletonResume.svelte";
import "skullet/styles.css";

const wait = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

it("shows content that returns while the previous content is still fading out", async () => {
	const target = document.body.appendChild(document.createElement("div"));
	const harness = mount(SkeletonResume, { target });
	await wait(1200);

	harness.show(null);
	flushSync();
	await wait(20);
	harness.show(["second"]);
	flushSync();
	await wait(1200);

	const item = [...target.querySelectorAll("p")].find((p) => p.textContent === "second");
	const pane = item?.closest<HTMLElement>("[skullet-pane]");
	expect(pane?.hasAttribute("skullet-exiting")).toBe(false);
	expect(pane?.inert).toBe(false);
	expect(pane && getComputedStyle(pane).opacity).toBe("1");

	unmount(harness);
	target.remove();
});
