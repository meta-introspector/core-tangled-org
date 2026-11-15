// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import { describe, expect, it } from "vitest";
import { paintOrder } from "#lib/components/landing/selfhost/electronics/iso.ts";
import { board, cartridge } from "#lib/components/landing/selfhost/electronics/pi.ts";

describe("board", () => {
	it("paints every part once", () => {
		const parts = [...board(), ...cartridge(20)];
		expect(new Set(paintOrder(parts).map((p) => p.id)).size).toBe(parts.length);
	});
});

describe("cartridge", () => {
	it("seats its socket on the header's base, clear of the pins' tops", () => {
		const header = board().find((p) => p.id === "header")!;
		const socket = cartridge(0).find((p) => p.id === "socket")!;
		expect(socket.z0).toBe(header.z1);
		expect(socket.x0).toBeLessThanOrEqual(header.x0);
		expect(socket.y1).toBeGreaterThanOrEqual(header.y1);
	});

	it("only shows its guides while it is off the board", () => {
		expect(cartridge(0).some((p) => p.kind === "guide")).toBe(false);
		expect(cartridge(30).filter((p) => p.kind === "guide")).toHaveLength(2);
	});
});
