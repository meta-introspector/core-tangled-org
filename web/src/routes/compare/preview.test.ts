// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import { render } from "svelte/server";
import { expect, it } from "vitest";
import Compare from "#routes/compare/+page.svelte";

it("does not advertise private imports on the public comparison page", async () => {
	const { body } = await render(Compare);
	expect(body).toContain("The importer copies your repositories");
	expect(body).not.toMatch(/including private ones/i);
});
