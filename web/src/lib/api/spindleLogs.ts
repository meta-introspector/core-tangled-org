// spindle websocket log stream
// replays from line one on connect and closes when all workflows settle

import { decodeFirst } from "@atcute/cbor";
import * as v from "@atcute/lexicons/validations";
import { spindleUrl } from "./spindle";
import * as SubscribeLogs from "./lexicons/types/sh/tangled/ci/subscribePipelineLogs";

export type LogControl = SubscribeLogs.Control;

export type LogData = SubscribeLogs.Data;

export type LogFrame =
	| { kind: "control"; control: LogControl }
	| { kind: "data"; data: LogData }
	| { kind: "error"; error: string; message: string };

// these codes come from indigo's event header format
const OP_MESSAGE = 1;
const OP_ERROR = -1;

// v.integer() rejects negative numbers, but indigo's error operation code is -1
const headerSchema = v.object({
	op: v.literalEnum([OP_MESSAGE, OP_ERROR]),
	t: v.optional(v.string())
});
const errorBodySchema = v.object({
	error: v.optional(v.string()),
	message: v.optional(v.string())
});

// decodes a binary websocket frame into a dag-cbor header and a body. if a frame does not
// match its lexicon, this function drops it and never returns a half-decoded frame
export const decodeLogFrame = (bytes: Uint8Array): LogFrame | null => {
	const [rawHeader, rest] = decodeFirst(bytes);
	const header = v.safeParse(headerSchema, rawHeader);
	if (!header.ok) return null;

	const [rawBody] = decodeFirst(rest);

	if (header.value.op === OP_ERROR) {
		const body = v.safeParse(errorBodySchema, rawBody);
		if (!body.ok) return null;
		return { kind: "error", error: body.value.error ?? "", message: body.value.message ?? "" };
	}

	switch (header.value.t) {
		case "#control": {
			const body = v.safeParse(SubscribeLogs.controlSchema, rawBody);
			return body.ok ? { kind: "control", control: body.value } : null;
		}
		case "#data": {
			const body = v.safeParse(SubscribeLogs.dataSchema, rawBody);
			return body.ok ? { kind: "data", data: body.value } : null;
		}
		default:
			return null;
	}
};

export const pipelineLogsUrl = (host: string, pipeline: string, workflows: string[]): string => {
	const url = new URL(
		"/xrpc/sh.tangled.ci.subscribePipelineLogs",
		`${spindleUrl(host).replace(/^http/, "ws")}/`
	);
	url.searchParams.set("pipeline", pipeline);
	for (const workflow of workflows) url.searchParams.append("workflows", workflow);
	return url.toString();
};

export interface LogStreamHandlers {
	onFrame: (frame: LogFrame) => void;
	onClose?: (clean: boolean) => void;
}

// opens a log subscription, and returns a teardown function
export const subscribePipelineLogs = (
	host: string,
	pipeline: string,
	workflows: string[],
	handlers: LogStreamHandlers
): (() => void) => {
	const socket = new WebSocket(pipelineLogsUrl(host, pipeline, workflows));
	socket.binaryType = "arraybuffer";
	let live = true;

	socket.onmessage = (event: MessageEvent<ArrayBuffer | string>) => {
		if (!live || !(event.data instanceof ArrayBuffer)) return;
		const frame = decodeLogFrame(new Uint8Array(event.data));
		if (frame) handlers.onFrame(frame);
	};

	socket.onclose = (event: CloseEvent) => {
		if (!live) return;
		live = false;
		handlers.onClose?.(event.wasClean);
	};

	// a refused upgrade triggers an error, then a close event, which the close handler already
	// handles
	socket.onerror = () => {};

	return () => {
		live = false;
		socket.close();
	};
};
