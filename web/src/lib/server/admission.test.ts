import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createGate } from "#lib/server/admission.ts";

beforeEach(() => vi.useFakeTimers());
afterEach(() => vi.useRealTimers());

describe("createGate", () => {
	it("lets in up to its limit and turns the next away when nothing may wait", async () => {
		const gate = createGate({ limit: 2, queue: 0, waitMs: 1_000 });
		const first = await gate.enter();
		const second = await gate.enter();
		expect([first, second]).not.toContain(undefined);
		await expect(gate.enter()).resolves.toBeUndefined();
		first?.();
		expect(await gate.enter()).toBeTypeOf("function");
	});

	it("hands a released slot to the oldest waiter", async () => {
		const gate = createGate({ limit: 1, queue: 2, waitMs: 1_000 });
		const first = await gate.enter();
		const order: string[] = [];
		const second = gate.enter().then((release) => {
			order.push("second");
			return release;
		});
		const third = gate.enter().then((release) => {
			order.push("third");
			return release;
		});
		first?.();
		(await second)?.();
		await third;
		expect(order).toEqual(["second", "third"]);
		expect(gate.active()).toBe(1);
	});

	it("turns a request away at once when the queue is full", async () => {
		const gate = createGate({ limit: 1, queue: 1, waitMs: 1_000 });
		await gate.enter();
		void gate.enter();
		await expect(gate.enter()).resolves.toBeUndefined();
		expect(gate.queued()).toBe(1);
	});

	it("gives up on a waiter after its wait and frees its place", async () => {
		const gate = createGate({ limit: 1, queue: 1, waitMs: 1_000 });
		const first = await gate.enter();
		const waiting = gate.enter();
		await vi.advanceTimersByTimeAsync(1_000);
		await expect(waiting).resolves.toBeUndefined();
		expect(gate.queued()).toBe(0);
		first?.();
		expect(gate.active()).toBe(0);
	});

	it("counts a release once however often it is called", async () => {
		const gate = createGate({ limit: 2, queue: 0, waitMs: 0 });
		const release = await gate.enter();
		await gate.enter();
		release?.();
		release?.();
		expect(gate.active()).toBe(1);
	});

	it("takes back a slot whose body nobody finishes", async () => {
		const gate = createGate({ limit: 1, queue: 0, waitMs: 0 });
		await gate.enter();
		await vi.advanceTimersByTimeAsync(300_000);
		expect(gate.active()).toBe(0);
	});
});
