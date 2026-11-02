import type { Delivery } from "#lib/api/webhooks.ts";

const delivery = (id: string, success: boolean, responseCode: number): Delivery => ({
	id,
	event: "push",
	webhook: "sample",
	url: "https://ci.example.org/hooks/tangled",
	success,
	responseCode,
	createdAt: "2026-07-28T09:00:00Z"
});

export const sampleDeliveries: Delivery[] = [
	delivery("01J0SAMPLEDELIVERY0000000001", true, 200),
	delivery("01J0SAMPLEDELIVERY0000000002", true, 200),
	delivery("01J0SAMPLEDELIVERY0000000003", false, 500)
];
