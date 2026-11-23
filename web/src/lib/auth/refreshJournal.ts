// workers have no localStorage. the next page with the same tokens reads this
export const REFRESH_MESSAGE = "tangled:refresh:v1";
export interface RefreshMessage {
	type: typeof REFRESH_MESSAGE;
	sub: string;
	ticket: string;
	fingerprint: string;
}

export interface SignedRefresh {
	url: string;
	proof: string;
	body: string;
}

export interface TokenResponse {
	status: number;
	headers: [string, string][];
	body: string;
	received: number;
}

export interface Receipt {
	ticket: string;
	fingerprint: string;
	response?: TokenResponse;
}

export const withRefreshLock = async <T>(sub: string, run: () => Promise<T>) =>
	navigator.locks.request(`tangled:refresh:${sub}`, () => run());

const transaction = <T>(
	mode: IDBTransactionMode,
	run: (store: IDBObjectStore) => IDBRequest<T>
): Promise<T> =>
	new Promise<T>((resolve, reject) => {
		const open = indexedDB.open("tangled.oauth.refresh", 1);
		let tx: IDBTransaction | undefined;
		let stopped = false;
		const stop = () => {
			stopped = true;
			clearTimeout(timer);
			try {
				tx?.abort();
			} catch {}
			reject(new Error("refresh journal unavailable"));
		};
		const timer = setTimeout(stop, 2000);
		open.onblocked = stop;
		open.onerror = () => {
			clearTimeout(timer);
			reject(open.error ?? new Error("refresh journal unavailable"));
		};
		open.onupgradeneeded = () => {
			if (stopped) open.transaction?.abort();
			else if (!open.result.objectStoreNames.contains("receipts")) {
				open.result.createObjectStore("receipts");
			}
		};
		open.onsuccess = () => {
			const db = open.result;
			try {
				if (stopped) return;
				tx = db.transaction("receipts", mode);
				const req = run(tx.objectStore("receipts"));
				tx.oncomplete = () => {
					clearTimeout(timer);
					resolve(req.result);
				};
				tx.onabort = () => {
					clearTimeout(timer);
					reject(req.error ?? tx?.error ?? new Error("refresh journal unavailable"));
				};
			} catch (error) {
				clearTimeout(timer);
				reject(error);
			} finally {
				db.close();
			}
		};
	});

export const readReceipt = (sub: string): Promise<Receipt | undefined> =>
	transaction("readonly", (store) => store.get(sub));
export const saveReceipt = (sub: string, receipt: Receipt) =>
	transaction("readwrite", (store) => store.put(receipt, sub));
export const dropReceipt = (sub: string) => transaction("readwrite", (store) => store.delete(sub));

export const asResponse = ({ status, headers, body, received }: TokenResponse) => {
	// atcute sets expires_at relative to when it reads the response, not when it arrived
	const elapsed = Math.floor((Date.now() - received) / 1000);
	if (status === 200 && elapsed >= 1) {
		try {
			const json = JSON.parse(body);
			if (json && typeof json === "object" && typeof json.expires_in === "number") {
				json.expires_in = Math.max(0, json.expires_in - elapsed);
				body = JSON.stringify(json);
			}
		} catch {
			// let atcute reject malformed token bodies
		}
	}
	return new Response(body || null, { status, headers });
};
