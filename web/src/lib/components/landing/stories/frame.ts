// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

import type { ComponentProps } from "svelte";
import LandingFrame from "#lib/components/landing/stories/LandingFrame.svelte";

type FrameProps = Omit<ComponentProps<typeof LandingFrame>, "children">;

/**
 * A story decorator that renders the story inside LandingFrame (the `.landing` scope, its
 * stylesheets and contexts): `decorators: [frame()]`, or `frame({ pad: false })` for a
 * full-width section.
 */
export function frame(props: FrameProps = {}) {
	// a Svelte decorator renders the story as the component's children, but storybook types it
	// as taking the story's own props, which the frame's don't match: `never` fits either slot
	return (() => ({ Component: LandingFrame, props })) as never;
}
