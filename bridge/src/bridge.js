// Orbot's bridge: joins each Playdate with its computer and relays already encrypted bytes. It stores and understands nothing.
//
//   /m/<room>   the computer, always connected      /c/<room>   its console (404 if the computer isn't there)
//   /pc/<1234>  a console waiting to be paired      /pm/<1234>  the computer that types its code (404 if nobody is there)
//
// The computer is notified with text: "+" a console arrives, "-" it leaves. It can throw it out with "x".
import { DurableObject } from "cloudflare:workers";

const ROUTE = /^\/(?:(m|c)\/([0-9a-f]{32})|(pm|pc)\/(\d{4}))$/;
const MAX = 8192;
const reply = (status) => new Response(null, { status });

export default {
	async fetch(request, env) {
		const r = ROUTE.exec(new URL(request.url).pathname);
		if (!r) return reply(404);
		if (request.headers.get("Upgrade")?.toLowerCase() !== "websocket") return reply(426);
		const ip = request.headers.get("CF-Connecting-IP") ?? "";
		if (env.LIMIT && !(await env.LIMIT.limit({ key: ip })).success) return reply(429);
		const name = r[2] ?? `p${r[4]}`;
		return env.ROOMS.get(env.ROOMS.idFromName(name)).fetch(request);
	},
};

export class Room extends DurableObject {
	// The last one to arrive on each side is the good one; the earlier ones are closing.
	current(side) {
		let best = null, n = -1;
		for (const ws of this.ctx.getWebSockets(side)) {
			const m = ws.deserializeAttachment()?.n ?? -1;
			if (ws.readyState === WebSocket.OPEN && m > n) { best = ws; n = m; }
		}
		return { ws: best, n };
	}

	async fetch(request) {
		const kind = new URL(request.url).pathname.split("/")[1];
		const pairing = kind.length === 2, side = kind.at(-1), other = side === "c" ? "m" : "c";
		const mine = this.current(side), theirs = this.current(other);
		const waits = side === (pairing ? "c" : "m"); // who may arrive first
		if (!waits && !theirs.ws) return reply(404);
		if (pairing && (mine.ws || (waits && theirs.ws))) return reply(409); // code already in use

		const [client, server] = Object.values(new WebSocketPair());
		this.ctx.acceptWebSocket(server, [side]);
		server.serializeAttachment({ n: mine.n + 1, side, pairing });
		mine.ws?.close(4000, "replaced");
		if (!pairing && side === "m") theirs.ws?.close(4001, "the computer restarted");
		if (!pairing && side === "c") theirs.ws.send("+");
		return new Response(null, { status: 101, webSocket: client });
	}

	webSocketMessage(ws, message) {
		const { n, side, pairing } = ws.deserializeAttachment();
		if (this.current(side).n !== n) return;
		const { ws: other } = this.current(side === "c" ? "m" : "c");
		if (typeof message === "string") {
			if (message === "x" && side === "m" && !pairing) other?.close(4002, "done");
		} else if (message.byteLength > MAX) ws.close(1009, "too long");
		else other?.send(message);
	}

	webSocketClose(ws) {
		const { n, side, pairing } = ws.deserializeAttachment();
		try { ws.close(); } catch {}
		if (this.current(side).n > n) return; // another one has already taken its place
		const { ws: other } = this.current(side === "c" ? "m" : "c");
		if (side === "c" && !pairing) other?.send("-");
		else other?.close(4003, "the other side left");
	}

	webSocketError(ws) { this.webSocketClose(ws); }
}
