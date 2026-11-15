// SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
// SPDX-License-Identifier: LicenseRef-Tangled-Brand

// the shared web logo, so the wordmark has one source
import { DOLLY, WORDMARK } from "../../web/src/lib/components/ui/logotype";

export const LOGOTYPE_SVG = `<svg class="h-8 w-auto" viewBox="0 0 129 32" fill="currentColor" xmlns="http://www.w3.org/2000/svg" role="img" aria-label="tangled">${[
  ...WORDMARK,
  DOLLY,
]
  .map((d) => `<path d="${d}"/>`)
  .join("")}</svg>`;
