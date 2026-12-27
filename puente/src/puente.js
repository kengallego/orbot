// Puente de Orbot: junta a cada Playdate con su ordenador y reenvía bytes ya cifrados. No guarda ni entiende nada.
//
//   /m/<sala>   el ordenador, siempre conectado      /c/<sala>   su consola (404 si el ordenador no está)
//   /pc/<1234>  una consola que espera emparejarse   /pm/<1234>  el ordenador que escribe su código (404 si no hay nadie)
//
// Al ordenador se le avisa con texto: "+" llega una consola, "-" se va. Él puede echarla con "x".
import { DurableObject } from "cloudflare:workers";

const RUTA = /^\/(?:(m|c)\/([0-9a-f]{32})|(pm|pc)\/(\d{4}))$/;
const MAX = 8192;
const nada = (status) => new Response(null, { status });

export default {
	async fetch(peticion, env) {
		const r = RUTA.exec(new URL(peticion.url).pathname);
		if (!r) return nada(404);
		if (peticion.headers.get("Upgrade")?.toLowerCase() !== "websocket") return nada(426);
		const ip = peticion.headers.get("CF-Connecting-IP") ?? "";
		if (env.LIMITE && !(await env.LIMITE.limit({ key: ip })).success) return nada(429);
		const nombre = r[2] ?? `p${r[4]}`;
		return env.SALAS.get(env.SALAS.idFromName(nombre)).fetch(peticion);
	},
};

export class Sala extends DurableObject {
	// El último en llegar de cada lado es el bueno; los anteriores se están cerrando.
	actual(lado) {
		let mejor = null, n = -1;
		for (const ws of this.ctx.getWebSockets(lado)) {
			const m = ws.deserializeAttachment()?.n ?? -1;
			if (ws.readyState === WebSocket.OPEN && m > n) { mejor = ws; n = m; }
		}
		return { ws: mejor, n };
	}

	async fetch(peticion) {
		const tipo = new URL(peticion.url).pathname.split("/")[1];
		const pareja = tipo.length === 2, lado = tipo.at(-1), otro = lado === "c" ? "m" : "c";
		const mio = this.actual(lado), suyo = this.actual(otro);
		const espera = lado === (pareja ? "c" : "m"); // quien puede llegar primero
		if (!espera && !suyo.ws) return nada(404);
		if (pareja && (mio.ws || (espera && suyo.ws))) return nada(409); // código ya en uso

		const [cliente, servidor] = Object.values(new WebSocketPair());
		this.ctx.acceptWebSocket(servidor, [lado]);
		servidor.serializeAttachment({ n: mio.n + 1, lado, pareja });
		mio.ws?.close(4000, "sustituido");
		if (!pareja && lado === "m") suyo.ws?.close(4001, "el ordenador se ha reiniciado");
		if (!pareja && lado === "c") suyo.ws.send("+");
		return new Response(null, { status: 101, webSocket: cliente });
	}

	webSocketMessage(ws, mensaje) {
		const { n, lado, pareja } = ws.deserializeAttachment();
		if (this.actual(lado).n !== n) return;
		const { ws: otro } = this.actual(lado === "c" ? "m" : "c");
		if (typeof mensaje === "string") {
			if (mensaje === "x" && lado === "m" && !pareja) otro?.close(4002, "fin");
		} else if (mensaje.byteLength > MAX) ws.close(1009, "demasiado largo");
		else otro?.send(mensaje);
	}

	webSocketClose(ws) {
		const { n, lado, pareja } = ws.deserializeAttachment();
		try { ws.close(); } catch {}
		if (this.actual(lado).n > n) return; // ya hay otro en su lugar
		const { ws: otro } = this.actual(lado === "c" ? "m" : "c");
		if (lado === "c" && !pareja) otro?.send("-");
		else otro?.close(4003, "el otro lado se ha ido");
	}

	webSocketError(ws) { this.webSocketClose(ws); }
}
