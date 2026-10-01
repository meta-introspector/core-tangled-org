import type { Component } from "svelte";
import type { SvelteHTMLElements } from "svelte/elements";

export type ChatSide = "sent" | "received";
export type ChatTone = "default" | "danger";

export interface ChatMessage {
	kind: "message";
	side: ChatSide;
	text: string;
}

export interface ChatEvent {
	kind: "event";
	icon: Component<SvelteHTMLElements["svg"]>;
	actor: string;
	action: string;
	target: string;
	tone?: ChatTone;
	badge?: boolean;
}

export type ChatLine = ChatMessage | ChatEvent;

export interface ChatCue {
	at: number;
	line: ChatLine;
}

export interface ChatScript {
	contact: string;
	label: string;
	cues: ChatCue[];
}
