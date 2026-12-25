// Orbot: mantén A, habla y escucha a Claude o a Codex. El ordenador hace el trabajo; ver mac/src/protocolo.rs.
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include "pd_api.h"
#include "monocypher.h"

static PlaydateAPI* pd;

// Idioma de la pantalla y de la voz. Para añadir otro: aquí, un texto más en cada T() y mac/src/idioma.rs.
enum { INGLES, ESPANOL, JAPONES, IDIOMAS };
static const struct { const char *codigo, *nombre; } idiomas[IDIOMAS] = { { "en", "English" }, { "es", "Español" }, { "ja", "日本語" } };
static int idioma = INGLES;
static const char* T(const char* es, const char* en, const char* ja) { return idioma == JAPONES ? ja : idioma == ESPANOL ? es : en; }

// ---------- Colas de audio (un hilo escribe y otro lee) ----------

typedef struct { uint8_t* datos; uint32_t tam; volatile uint32_t ent, sal; } Cola; // tam: potencia de 2
#define BARRERA() __sync_synchronize()
static uint32_t cola_usado(Cola* c) { return c->ent - c->sal; }
static uint32_t cola_libre(Cola* c) { return c->tam - cola_usado(c); }
static void cola_meter(Cola* c, uint8_t b) { c->datos[c->ent & (c->tam - 1)] = b; BARRERA(); c->ent++; }
static uint8_t cola_sacar(Cola* c) { uint8_t b = c->datos[c->sal & (c->tam - 1)]; BARRERA(); c->sal++; return b; }

static uint8_t mic_mem[1 << 16], voz_mem[1 << 20]; // ~4,5 s de subida y ~47 s de respuesta
static Cola mic = { mic_mem, sizeof mic_mem, 0, 0 }, voz = { voz_mem, sizeof voz_mem, 0, 0 };

static uint8_t a_mulaw(int s) {
	int signo = s < 0 ? 0x80 : 0, e = 7;
	if (s < 0) s = -s;
	if (s > 32635) s = 32635;
	s += 132;
	for (int m = 0x4000; e > 0 && !(s & m); m >>= 1) e--;
	return ~(signo | (e << 4) | ((s >> (e + 3)) & 0x0f));
}
static int de_mulaw(uint8_t u) {
	u = ~u;
	int v = ((((u & 0x0f) << 3) + 132) << ((u >> 4) & 7)) - 132;
	return u & 0x80 ? -v : v;
}

static volatile float nivel_mic, nivel_voz;
static volatile int grabando, sonando, fin_voz, vaciar;

static int al_micro(void* ctx, int16_t* d, int n) { // 44100 → 14700 Hz
	static int suma, fase;
	if (!grabando) return 1;
	int total = 0;
	for (int i = 0; i < n; i++) {
		total += abs(d[i]);
		suma += d[i];
		if (++fase == 3) { if (cola_libre(&mic)) cola_meter(&mic, a_mulaw(suma / 3)); suma = fase = 0; }
	}
	if (n) nivel_mic = total / (n * 32768.0f);
	return 1;
}

static int al_altavoz(void* ctx, int16_t* izq, int16_t* der, int n) { // 22050 → 44100 Hz
	static int previa;
	if (vaciar) { voz.sal = voz.ent; sonando = previa = 0; vaciar = 0; }
	if (!sonando) {
		uint32_t hay = cola_usado(&voz);
		if (hay >= 5500 || (fin_voz && hay)) sonando = 1;
		else { nivel_voz = 0; return 0; }
	}
	int total = 0;
	for (int i = 0; i < n; i += 2) {
		int m = 0;
		if (cola_usado(&voz)) m = de_mulaw(cola_sacar(&voz)); else sonando = 0;
		izq[i] = (previa + m) / 2;
		if (i + 1 < n) izq[i + 1] = m;
		previa = m;
		total += abs(m);
	}
	if (n) nivel_voz = total * 2 / (n * 32768.0f);
	return 1;
}

// ---------- Estado ----------

typedef enum { CONECTANDO, EMPAREJAR, LISTA, ESCUCHA, PIENSA, HABLA } Estado;
static Estado estado = CONECTANDO;
static char aviso[128] = "", codigo[16] = "", ficha[40] = "", servidor[64] = "", sala[33] = ""; // sala: la del ordenador emparejado
static int puerto = 80, ignorar = 0, desde = 0;

static int ahora(void) { return (int)pd->system->getCurrentTimeMilliseconds(); }
static void pasar_a(Estado e) { estado = e; desde = ahora(); }
static void avisar_n(const char* t, int n) {
	if (n > (int)sizeof aviso - 1) for (n = sizeof aviso - 1; n && (t[n] & 0xc0) == 0x80; n--); // sin partir una letra
	memcpy(aviso, t, n);
	aviso[n] = 0;
}
static void avisar(const char* t) { avisar_n(t, (int)strlen(t)); }

// ---------- Charla: texto partido en líneas según llega, para medir y dibujar solo lo necesario ----------

enum { TU, IA };
#define ANCHO_TEXTO 286
#define ALTO_LINEA 22
#define MARGEN 6     // entre el borde de la burbuja y su texto
#define SEPARACION 8 // entre burbujas
#define ALTO_VISTA 210
typedef struct { uint16_t ini; uint8_t n; uint16_t ancho; int y; } Linea;
typedef struct { uint16_t linea, ancho; uint8_t de; } Mensaje; // linea: la primera
static char charla[24000];
static Linea lineas[1200];
static Mensaje mensajes[200];
static int charla_n, lineas_n, mensajes_n, alto, sucio = 1, turno_nuevo = 1;
static int seguir = 1; // abajo del todo: la vista acompaña al texto nuevo
static float bajada;
static LCDFont *fuente, *fuente_grande, *fuente_chica;

static int medir(const char* t, int n) { return pd->graphics->getTextWidth(fuente, t, n, kUTF8Encoding, 0); }
static void vaciar_charla(void) { charla_n = lineas_n = mensajes_n = alto = 0; bajada = 0; seguir = sucio = turno_nuevo = 1; }

static void olvidar_antiguos(void) { // la mitad más vieja, por mensajes enteros
	int k = 1;
	while (k < mensajes_n - 1 && lineas[mensajes[k].linea].ini < charla_n / 2 && mensajes[k].linea < lineas_n / 2) k++;
	if (mensajes_n < 2) { vaciar_charla(); return; }
	int l = mensajes[k].linea, c = lineas[l].ini, y = lineas[l].y - MARGEN;
	memmove(charla, charla + c, charla_n - c);
	memmove(lineas, lineas + l, (lineas_n - l) * sizeof *lineas);
	memmove(mensajes, mensajes + k, (mensajes_n - k) * sizeof *mensajes);
	charla_n -= c; lineas_n -= l; mensajes_n -= k; alto -= y; bajada -= y;
	for (int i = 0; i < lineas_n; i++) { lineas[i].ini -= c; lineas[i].y -= y; }
	for (int i = 0; i < mensajes_n; i++) mensajes[i].linea -= l;
}

static int letra(int i) { // código Unicode de la letra que empieza en i
	const uint8_t* c = (const uint8_t*)charla + i;
	return i + 2 < charla_n && *c >= 0xe0 && *c < 0xf0 ? (c[0] & 15) << 12 | (c[1] & 63) << 6 | (c[2] & 63) : *c;
}
static int pegada(int u) { // signos japoneses que no pueden empezar línea
	static const uint16_t signos[] = { 0x3001, 0x3002, 0xff0c, 0xff0e, 0x30fb, 0xff1a, 0xff1b, 0xff1f, 0xff01, 0x30fc, 0x3005, 0x300d, 0x300f, 0x3011, 0x3015, 0x3009, 0x300b, 0xff09, 0xff3d, 0xff5d, 0xff5e, 0x301c,
		0x3041, 0x3043, 0x3045, 0x3047, 0x3049, 0x3063, 0x3083, 0x3085, 0x3087, 0x30a1, 0x30a3, 0x30a5, 0x30a7, 0x30a9, 0x30c3, 0x30e3, 0x30e5, 0x30e7 };
	for (int i = 0; i < (int)(sizeof signos / sizeof *signos); i++) if (signos[i] == u) return 1;
	return 0;
}
static int que_abre(int u) { return u == 0x300c || u == 0x300e || u == 0x3010 || u == 0xff08; }

static int trozo(int q) { // dónde acaba lo que no se puede partir: una palabra o, en japonés, una letra
	while (q < charla_n && charla[q] == ' ') q++;
	if (letra(q) < 0x2e80) while (q < charla_n && charla[q] != ' ' && charla[q] != '\n' && letra(q) < 0x2e80) q++;
	else { while (que_abre(letra(q))) q += 3; if (letra(q) >= 0x2e80) q += 3; }
	while (q < charla_n && pegada(letra(q))) q += 3;
	return q < charla_n ? q : charla_n;
}

static void partir(void) { // rehace la última línea y las que hagan falta detrás
	Mensaje* m = &mensajes[mensajes_n - 1];
	for (int p = lineas[lineas_n - 1].ini;;) {
		Linea* l = &lineas[lineas_n - 1];
		int fin = p, ancho = 0;
		while (fin < charla_n && charla[fin] != '\n') {
			int q = trozo(fin);
			int a = q - p < 250 ? medir(charla + p, q - p) : 9999;
			if (a > ANCHO_TEXTO) {
				if (fin > p) break;
				for (q = p, ancho = 0; q < charla_n; ) { // palabra más larga que la línea
					int k = q + 1;
					while (k < charla_n && (charla[k] & 0xc0) == 0x80) k++;
					a = medir(charla + p, k - p);
					if (a > ANCHO_TEXTO) break;
					q = k; ancho = a;
				}
				fin = q;
				break;
			}
			fin = q; ancho = a;
		}
		l->ini = p; l->n = fin - p; l->ancho = ancho;
		if (ancho > m->ancho) m->ancho = ancho;
		if (fin >= charla_n) break;
		if (charla[fin] == '\n') fin++;
		else while (fin < charla_n && charla[fin] == ' ') fin++;
		if (lineas_n == (int)(sizeof lineas / sizeof *lineas)) { charla_n = l->ini + l->n; break; }
		lineas[lineas_n] = (Linea) { fin, 0, 0, l->y + ALTO_LINEA };
		lineas_n++;
		p = fin;
	}
	alto = lineas[lineas_n - 1].y + ALTO_LINEA + MARGEN;
}

static void anotar(int de, const char* t, int n) {
	int nuevo = !mensajes_n || mensajes[mensajes_n - 1].de != de || (de == TU && turno_nuevo);
	if (de == TU) turno_nuevo = 0;
	if (nuevo) while (n && (*t == '\n' || *t == ' ')) { t++; n--; }
	if (!n) return;
	if (charla_n + n >= (int)sizeof charla || lineas_n + n / 8 + 40 > (int)(sizeof lineas / sizeof *lineas) || mensajes_n == (int)(sizeof mensajes / sizeof *mensajes)) {
		olvidar_antiguos();
		if (!mensajes_n) nuevo = 1;
	}
	if (nuevo) {
		mensajes[mensajes_n++] = (Mensaje) { lineas_n, 0, de };
		lineas[lineas_n++] = (Linea) { charla_n, 0, 0, (alto ? alto + SEPARACION : 0) + MARGEN };
	}
	memcpy(charla + charla_n, t, n);
	charla_n += n;
	partir();
	sucio = 1;
}

// ---------- Historial; ver mac/src/historial.rs ----------

typedef struct { char motor, id[40], cuando[12], carpeta[28], titulo[76]; } Guardada;
static Guardada guardadas[30];
static char motores[4] = ""; // 'c' Claude, 'x' Codex
static char motor = 'c';
static int guardadas_n, cargando, historial, elegida, confirmar;
static const char* nombre(char m) { return m == 'x' ? "Codex" : "Claude"; }

static void guardar_entrada(const char* d, int n) {
	if (n < 2 || guardadas_n == (int)(sizeof guardadas / sizeof *guardadas)) return;
	Guardada* g = &guardadas[guardadas_n];
	struct { char* en; int max; } campos[] = { { g->id, sizeof g->id }, { g->cuando, sizeof g->cuando }, { g->carpeta, sizeof g->carpeta }, { g->titulo, sizeof g->titulo } };
	g->motor = d[0];
	int p = 1;
	for (int i = 0; i < 4; i++) {
		int k = 0;
		while (p + k < n && d[p + k]) k++;
		if (p + k >= n || k >= campos[i].max) return; // no cabe o no está entera
		memcpy(campos[i].en, d + p, k + 1);
		p += k + 1;
	}
	guardadas_n++;
	sucio = 1;
}

// ---------- Red: WebSocket con cifrado propio; ver mac/src/cifra.rs ----------

static TCPConnection* con;
static enum { RED_PERMISO, RED_ESPERA_PERMISO, RED_LIBRE, RED_ABRIENDO, RED_SALUDO, RED_ABIERTA, RED_ROTA, RED_PAUSA, RED_NEGADA, RED_DIAG } red = RED_PERMISO;
static int reintento;
static uint8_t tx[1 << 16], rx[8192];
static int tx_n, rx_n, ultimo_dato, ultimo_ping;
static volatile int cerrada;
static char motivo[64] = ""; // por qué falló el último intento
static uint8_t cab[14], control[125]; // cabecera y mensaje de control a medio recibir
static char saludo[16];
static int cab_n, control_n, resta, saludo_n, fin_saludo;
static uint8_t clave_mac[32], semilla[32], mia[32], mia_publica[32], clave_sube[32], clave_baja[32];
static uint8_t mensaje[4096 + 3 + 16]; // un mensaje cifrado a medio recibir
static int mensaje_n, cifrado;
static uint64_t subidos, bajados;

static void con_numero(char* en, const char* t, int numero) { // "texto" o "texto 404"; en: 64 bytes
	char c[12];
	int i = sizeof c - 1, v = abs(numero);
	c[i] = 0;
	while (v) { c[--i] = '0' + v % 10; v /= 10; }
	if (numero < 0) c[--i] = '-';
	if (numero) c[--i] = ' ';
	en[0] = 0;
	strncat(en, t, 48);
	strcat(en, c + i);
}
static void fallar(const char* t, int numero) { con_numero(motivo, t, numero); red = RED_ROTA; }

static void marco(int tipo, const uint8_t* a, int na, const uint8_t* b, int nb) { // el cliente siempre enmascara
	int n = na + nb;
	if (tx_n + n + 8 > (int)sizeof tx) { fallar(T("La conexión va muy lenta", "The connection is too slow", "通信が遅すぎます"), 0); return; }
	tx[tx_n++] = 0x80 | tipo;
	if (n < 126) tx[tx_n++] = 0x80 | n;
	else { tx[tx_n++] = 0x80 | 126; tx[tx_n++] = n >> 8; tx[tx_n++] = n & 255; }
	uint8_t* m = tx + tx_n;
	for (int i = 0; i < 4; i++) tx[tx_n++] = rand() >> 4;
	for (int i = 0; i < n; i++) tx[tx_n++] = (i < na ? a[i] : b[i - na]) ^ m[i & 3];
}

static void enviar(char tipo, const void* d, int n) {
	uint8_t b[600], mac[16];
	if (red != RED_ABIERTA || !cifrado || n + 3 > (int)sizeof b) return;
	b[0] = tipo; b[1] = n & 255; b[2] = n >> 8;
	if (n) memcpy(b + 3, d, n);
	uint8_t vez[24] = { 0 };
	memcpy(vez, &subidos, 8);
	subidos++;
	crypto_aead_lock(b, mac, clave_sube, vez, NULL, 0, b, n + 3);
	marco(2, b, n + 3, mac, 16);
}

// La consola no tiene generador de azar: se acumula el ruido del acelerómetro y del reloj, y lo acumulado se guarda
// para la próxima vez. No se conecta hasta tener bastante.
static int ruido_n;
static void mezclar(const void* d, int n) {
	uint8_t t[32 + 64];
	memcpy(t, semilla, 32);
	memcpy(t + 32, d, n < 64 ? n : 64);
	crypto_blake2b(semilla, 32, t, 32 + (n < 64 ? n : 64));
}
static void juntar_ruido(void) {
	static int vueltas;
	static float previo[3];
	if (ruido_n >= 64) return;
	if (!vueltas++) pd->system->setPeripheralsEnabled(kAccelerometer);
	struct { float a[3], reloj; unsigned s, ms; } m;
	pd->system->getAccelerometer(&m.a[0], &m.a[1], &m.a[2]);
	m.reloj = pd->system->getElapsedTime();
	m.s = pd->system->getSecondsSinceEpoch(&m.ms);
	mezclar(&m, sizeof m);
	if (memcmp(previo, m.a, sizeof previo)) ruido_n++;
	memcpy(previo, m.a, sizeof previo);
	if (vueltas > 300) ruido_n = 64; // 10 s: no dejar la consola inservible si el sensor no responde
	if (ruido_n >= 64) pd->system->setPeripheralsEnabled(kNone);
}
static void azar(uint8_t* en) {
	struct { unsigned s, ms; float reloj; uint32_t audio; } m;
	m.s = pd->system->getSecondsSinceEpoch(&m.ms);
	m.reloj = pd->system->getElapsedTime();
	m.audio = mic.ent;
	mezclar(&m, sizeof m);
	uint8_t h[64];
	crypto_blake2b(h, 64, semilla, 32);
	memcpy(semilla, h, 32);
	memcpy(en, h + 32, 32);
	crypto_wipe(h, 64);
	SDFile* f = pd->file->open("semilla.bin", kFileWrite);
	if (f) { pd->file->write(f, semilla, 32); pd->file->close(f); }
}

// ---------- Emparejar; ver mac/src/emparejar.rs ----------

static void codigo_nuevo(void) { // "482 190 735"
	uint8_t a[32];
	azar(a);
	for (int i = 0, j = 0; i < 9; i++) { // 24 bits por cifra: sesgo despreciable
		uint32_t v = (uint32_t)a[i * 3] << 16 | a[i * 3 + 1] << 8 | a[i * 3 + 2];
		if (i && i % 3 == 0) codigo[j++] = ' ';
		codigo[j++] = '0' + v % 10;
		codigo[j] = 0;
	}
	crypto_wipe(a, 32);
}
static void cifras(char* en) { for (const char* c = codigo; *c; c++) if (*c != ' ') *en++ = *c; *en = 0; }

static void olvidar(void) {
	sala[0] = ficha[0] = 0;
	pd->file->unlink("pareja.bin", 0);
}

static int probar_codigo(const uint8_t* suya) { // CPace: la misma clave solo si el código es el mismo
	static const uint8_t cero[32];
	char c[12 + 10] = "orbot-codigo";
	uint8_t h[64], base[32], comun[32];
	cifras(c + 12);
	crypto_blake2b(h, 64, (uint8_t*)c, 21);
	crypto_elligator_map(base, h);
	azar(mia);
	crypto_x25519(mia_publica, mia, base);
	crypto_x25519(comun, mia, suya);
	crypto_wipe(mia, 32);
	if (!crypto_verify32(comun, cero)) return 0;
	uint8_t t[12 + 96];
	memcpy(t, "orbot-pareja", 12);
	memcpy(t + 12, comun, 32);
	memcpy(t + 44, suya, 32);
	memcpy(t + 76, mia_publica, 32);
	crypto_blake2b(h, 64, t, sizeof t);
	memcpy(clave_sube, h, 32);
	memcpy(clave_baja, h + 32, 32);
	crypto_wipe(t, sizeof t);
	crypto_wipe(h, 64);
	crypto_wipe(comun, 32);
	subidos = bajados = 0;
	marco(2, mia_publica, 32, NULL, 0);
	cifrado = 1;
	enviar('E', NULL, 0);
	return 1;
}

static void guardar_pareja(const uint8_t* d) { // clave del ordenador, sala y ficha
	memcpy(clave_mac, d, 32);
	memcpy(sala, d + 32, 32); sala[32] = 0;
	memcpy(ficha, d + 64, 32); ficha[32] = 0;
	SDFile* f = pd->file->open("pareja.bin", kFileWrite);
	if (f) { pd->file->write(f, d, 96); pd->file->close(f); }
}

static void ofrecer_clave(void) {
	azar(mia);
	crypto_x25519_public_key(mia_publica, mia);
	marco(2, mia_publica, 32, NULL, 0);
}

static void acordar_clave(const uint8_t* suya) {
	uint8_t t[6 + 32 * 5], h[64];
	memcpy(t, "orbot1", 6);
	crypto_x25519(t + 6, mia, clave_mac);
	crypto_x25519(t + 38, mia, suya);
	memcpy(t + 70, mia_publica, 32);
	memcpy(t + 102, clave_mac, 32);
	memcpy(t + 134, suya, 32);
	crypto_blake2b(h, 64, t, sizeof t);
	memcpy(clave_sube, h, 32);
	memcpy(clave_baja, h + 32, 32);
	crypto_wipe(mia, 32);
	crypto_wipe(t, sizeof t);
	crypto_wipe(h, 64);
	subidos = bajados = 0;
	cifrado = 1;
}

static void abrir_mensaje(void) { // el mensaje completo pasa descifrado a rx
	int n = mensaje_n;
	mensaje_n = 0;
	if (!cifrado) {
		if (n != 32) { fallar(T("Respuesta no válida", "Invalid answer", "応答が正しくありません"), 0); return; }
		if (!sala[0]) { if (!probar_codigo(mensaje)) fallar(T("Respuesta no válida", "Invalid answer", "応答が正しくありません"), 0); return; }
		acordar_clave(mensaje);
		enviar('H', ficha, (int)strlen(ficha));
		return;
	}
	uint8_t vez[24] = { 0 };
	memcpy(vez, &bajados, 8);
	bajados++;
	n -= 16;
	if (n < 3 || crypto_aead_unlock(rx + rx_n, mensaje + n, clave_baja, vez, NULL, 0, mensaje, n)) { fallar(sala[0] ? T("La clave no coincide", "The key doesn't match", "鍵が一致しません") : T("Ese código no valía", "That code didn't work", "コードが無効でした"), 0); return; }
	rx_n += n;
}

static void pedir(const char* t) { int n = (int)strlen(t); memcpy(tx + tx_n, t, n); tx_n += n; }
static void saludar(void) {
	pedir("GET ");
	if (sala[0]) { pedir("/c/"); pedir(sala); }
	else { char c[10]; codigo_nuevo(); cifras(c); c[4] = 0; pedir("/pc/"); pedir(c); } // las otras 5 cifras no salen de aquí
	pedir(" HTTP/1.1\r\nHost: ");
	pedir(servidor);
	pedir("\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n"
		"Sec-WebSocket-Key: T3Jib3QsIFBsYXlkYXRlIQ==\r\nUser-Agent: Orbot\r\nngrok-skip-browser-warning: 1\r\n\r\n");
}

static enum { MIC_SIN_PEDIR, MIC_PIDIENDO, MIC_SI, MIC_NO } permiso_mic = MIC_SIN_PEDIR;
static void al_permiso_mic(bool si, void* ud) { permiso_mic = si ? MIC_SI : MIC_NO; }
static void pedir_micro(void) { // obligatorio desde el sistema 3.1
	if (permiso_mic != MIC_SIN_PEDIR) return;
	permiso_mic = MIC_PIDIENDO;
	enum accessReply r = pd->sound->requestMicAccess(T("Orbot te escucha solo mientras mantienes A.", "Orbot only listens while you hold A.", "Orbot only listens while you hold A."), al_permiso_mic, NULL);
	if (r != kAccessAsk) permiso_mic = r == kAccessAllow ? MIC_SI : MIC_NO;
}

static void parar_micro(void) {
	if (!grabando) return;
	grabando = 0;
	nivel_mic = 0;
	pd->sound->setMicCallback(NULL, NULL, kMicInputAutodetect);
}

static void al_cerrar(TCPConnection* c, PDNetErr e) { if (c == con) cerrada = 1; }
static void al_abrir(TCPConnection* c, PDNetErr e, void* ud) {
	if (c != con) return;
	if (e != NET_OK) { fallar(T("Sin conexión: error", "No connection: error", "接続できません: エラー"), e); return; }
	red = RED_SALUDO;
	ultimo_dato = ahora();
	saludar();
}
static void al_permiso(bool si, void* ud) { red = si ? RED_LIBRE : RED_NEGADA; }

static int modo_texto;
static char abierta[84]; // título de la charla que se está abriendo
static void pedir_historial(void) { guardadas_n = 0; cargando = 1; enviar('L', NULL, 0); }

static void recibir(char tipo, const char* d, int n) {
	if (tipo == 'C') { if (ignorar) ignorar--; return; }
	if (ignorar) return; // restos de un turno cancelado
	switch (tipo) {
		case 'O':
			motivo[0] = 0;
			motores[0] = 0;
			strncat(motores, d, n < 3 ? n : 3);
			if (motores[0]) motor = motores[0];
			enviar('I', idiomas[idioma].codigo, 2);
			vaciar_charla(); // si se retoma la de antes, llega ahora
			avisar("");
			pasar_a(LISTA);
			pedir_micro();
			if (historial) pedir_historial();
			break;
		case 'I': guardar_entrada(d, n); break;
		case 'J': cargando = 0; sucio = 1; break;
		case 'B': vaciar_charla(); if (n) motor = d[0]; break;
		case 'Y': // en modo texto ya se ve cuál es
			turno_nuevo = 1;
			avisar(modo_texto ? "" : abierta);
			abierta[0] = 0;
			desde = ahora();
			break;
		case 'G': // el ordenador cierra al recibir la respuesta y se vuelve a entrar, ya por su sala
			if (n != 96 || sala[0]) break;
			enviar('O', NULL, 0);
			guardar_pareja((const uint8_t*)d);
			break;
		case 'U': olvidar(); red = RED_ROTA; break;
		case 'T': anotar(TU, d, n); break;
		case 'D': anotar(IA, d, n); if (estado == PIENSA) desde = ahora(); break;
		case 'W': if (estado == PIENSA) desde = ahora(); avisar_n(d, n); break;
		case 'P': for (int i = 0; i < n; i++) cola_meter(&voz, (uint8_t)d[i]); break;
		case 'F': fin_voz = 1; break;
		case 'R': avisar_n(d, n); vaciar = 1; pasar_a(LISTA); break;
	}
}

static void leer_tramas(void) {
	int p = 0;
	while (rx_n - p >= 3) {
		int n = rx[p + 1] | rx[p + 2] << 8;
		if (n + 3 > (int)sizeof rx) { red = RED_ROTA; return; }
		if (rx_n - p < n + 3) break;
		if (rx[p] == 'P' && !ignorar && (int)cola_libre(&voz) < n) break; // el Mac espera a que haya sitio
		recibir((char)rx[p], (char*)rx + p + 3, n);
		p += n + 3;
	}
	if (p) { memmove(rx, rx + p, rx_n - p); rx_n -= p; }
}

static void desempaquetar(const uint8_t* d, int n) { // bytes de la red → saludo HTTP, cabeceras y datos
	for (int i = 0; i < n && (red == RED_SALUDO || red == RED_ABIERTA); ) {
		if (red == RED_SALUDO) {
			uint8_t b = d[i++];
			if (saludo_n < 15) saludo[saludo_n++] = b;
			fin_saludo = b == "\r\n\r\n"[fin_saludo] ? fin_saludo + 1 : b == '\r';
			if (fin_saludo < 4) continue;
			int codigo_http = saludo_n > 12 ? atoi(saludo + 9) : 0;
			if (codigo_http == 101) { red = RED_ABIERTA; ultimo_ping = ahora(); if (sala[0]) ofrecer_clave(); else { motivo[0] = 0; pasar_a(EMPAREJAR); } }
			else if (codigo_http == 404) fallar(T("Abre Orbot en tu ordenador", "Open Orbot on your computer", "PCでOrbotを開いてください"), 0);
			else if (codigo_http == 409) fallar(T("Buscando otro código", "Getting another code", "別のコードを取得中"), 0);
			else if (codigo_http == 429) fallar(T("Demasiados intentos", "Too many attempts", "試行回数が多すぎます"), 0);
			else fallar(T("El puente responde", "The bridge answered", "ブリッジの応答:"), codigo_http);
		} else if (!resta) {
			cab[cab_n++] = d[i++];
			if (cab_n < 2) continue;
			int largo = cab[1] & 127, extra = largo == 126 ? 2 : 0;
			if (largo == 127 || cab[1] & 128 || ((cab[0] & 8) && largo > 125)) { fallar(T("Respuesta no válida", "Invalid answer", "応答が正しくありません"), 0); return; }
			if (cab_n < 2 + extra) continue;
			resta = extra ? cab[2] << 8 | cab[3] : largo;
			cab_n = control_n = 0;
			if ((cab[0] & 15) == 8) { cerrada = 1; return; } // lo recibido antes se lee igualmente
			if (!resta && (cab[0] & 15) == 9) marco(10, NULL, 0, NULL, 0);
			if (!resta && cab[0] & 128 && !(cab[0] & 8)) abrir_mensaje();
		} else {
			int k = resta < n - i ? resta : n - i;
			if (cab[0] & 8) { memcpy(control + control_n, d + i, k); control_n += k; }
			else if (mensaje_n + k > (int)sizeof mensaje) { fallar(T("Respuesta no válida", "Invalid answer", "応答が正しくありません"), 0); return; }
			else { memcpy(mensaje + mensaje_n, d + i, k); mensaje_n += k; }
			i += k;
			resta -= k;
			if (!resta && (cab[0] & 15) == 9) marco(10, control, control_n, NULL, 0);
			if (!resta && cab[0] & 128 && !(cab[0] & 8)) abrir_mensaje();
		}
	}
}

// ---------- Diagnóstico: prueba cada tramo por separado ----------

enum { D_PENDIENTE = 1, D_PROBANDO, D_NEGADO, D_TARDE, D_VACIO }; // 0 va bien; negativo, error de la consola
static struct { const char *nombre, *servidor; int puerto, tls, res, ms; } prueba[] = {
	{ "play.date", "play.date", 443, 1 },
	{ "Orbot", servidor, 80, 0 },
};
#define PRUEBAS ((int)(sizeof prueba / sizeof *prueba))
static int diag_pedido, diag_i, diag_fase, diag_desde;
static volatile int diag_permiso, diag_res;
static TCPConnection* diag_tcp;

static void diag_acceso(bool si, void* ud) { diag_permiso = si ? 1 : -1; }
static void diag_abierta(TCPConnection* c, PDNetErr e, void* ud) { if (c == diag_tcp && diag_res == D_PROBANDO) diag_res = e; }
static void diag_empezar(void) {
	for (int i = 0; i < PRUEBAS; i++) prueba[i].res = D_PENDIENTE;
	diag_pedido = diag_i = diag_fase = 0;
	red = RED_DIAG;
}

static void diagnosticar(void) {
	const struct playdate_tcp* tcp = pd->network->tcp;
	if (diag_i >= PRUEBAS) return;
	const char* s = prueba[diag_i].servidor;
	int p = prueba[diag_i].puerto, t = prueba[diag_i].tls;
	if (diag_fase == 0) {
		const char* para = T("Comprobar por qué Orbot no conecta.", "Check why Orbot can't connect.", "Check why Orbot can't connect.");
		prueba[diag_i].res = diag_res = D_PROBANDO;
		diag_permiso = 0;
		diag_fase = 1;
		enum accessReply r = tcp->requestAccess(s, p, t, para, diag_acceso, NULL);
		if (r != kAccessAsk) diag_permiso = r == kAccessAllow ? 1 : -1;
	} else if (diag_fase == 1 && diag_permiso) {
		diag_desde = ahora();
		diag_fase = 2;
		if (diag_permiso < 0) diag_res = D_NEGADO;
		else {
			if (!(diag_tcp = tcp->newConnection(s, p, t))) { diag_res = D_VACIO; return; }
			tcp->setConnectTimeout(diag_tcp, 15000);
			PDNetErr e = tcp->open(diag_tcp, diag_abierta, NULL);
			if (e != NET_OK) diag_res = e;
		}
	} else if (diag_fase == 2) {
		if (diag_res == D_PROBANDO && ahora() - diag_desde > 20000) diag_res = D_TARDE;
		if (diag_res == D_PROBANDO) return;
		prueba[diag_i].res = diag_res;
		prueba[diag_i].ms = ahora() - diag_desde;
		if (diag_tcp) { TCPConnection* c = diag_tcp; diag_tcp = NULL; tcp->close(c); tcp->release(c); }
		diag_fase = 0;
		diag_i++;
	}
}

static void atender_red(void) {
	juntar_ruido();
	if (red == RED_DIAG) { diagnosticar(); return; }
	if (diag_pedido && red == RED_PAUSA) { diag_empezar(); return; }
	const struct playdate_tcp* tcp = pd->network->tcp;
	if (red == RED_PERMISO) {
		red = RED_ESPERA_PERMISO;
		enum accessReply r = tcp->requestAccess(servidor, puerto, false, T("Orbot habla con la IA de tu ordenador.", "Orbot talks to the AI on your computer.", "Orbot talks to the AI on your computer."), al_permiso, NULL);
		if (r == kAccessAllow) red = RED_LIBRE;
		if (r == kAccessDeny) red = RED_NEGADA;
	} else if (red == RED_LIBRE) {
		if (ruido_n < 64) return;
		tx_n = rx_n = ignorar = cerrada = cab_n = resta = saludo_n = fin_saludo = mensaje_n = cifrado = 0;
		con = tcp->newConnection(servidor, puerto, false);
		if (!con) { fallar(T("No puedo abrir la red", "Can't open the network", "ネットワークを開けません"), 0); return; }
		red = RED_ABRIENDO;
		ultimo_dato = ahora();
		tcp->setConnectTimeout(con, 15000);
		tcp->setReadTimeout(con, 50);
		tcp->setReadBufferSize(con, 16384);
		tcp->setConnectionClosedCallback(con, al_cerrar);
		PDNetErr e = tcp->open(con, al_abrir, NULL);
		if (e != NET_OK) fallar(T("Sin conexión: error", "No connection: error", "接続できません: エラー"), e);
	} else if (red == RED_ABRIENDO) {
		if (cerrada) fallar(T("Sin conexión", "No connection", "接続できません"), tcp->getError(con));
		else if (ahora() - ultimo_dato > 20000) fallar(T("Internet no responde", "The internet isn't responding", "インターネットの応答なし"), 0);
	} else if (red == RED_SALUDO || red == RED_ABIERTA) {
		static uint8_t crudo[sizeof rx];
		int era_cerrada = cerrada, leido = 0;
		for (int i = 0; i < 8 && (red == RED_SALUDO || red == RED_ABIERTA); i++) {
			int hay = (int)tcp->getBytesAvailable(con), sitio = (int)sizeof rx - rx_n - mensaje_n; // lo leído siempre cabe en rx ya descifrado
			if (hay > 0 && sitio > 0) {
				int n = tcp->read(con, crudo, hay < sitio ? hay : sitio);
				if (n < 0 && n != NET_READ_BUSY && n != NET_READ_TIMEOUT) { fallar(T("Conexión cortada: error", "Connection lost: error", "接続が切れました: エラー"), n); return; }
				if (n > 0) { leido = 1; ultimo_dato = ahora(); desempaquetar(crudo, n); }
			}
			if (red == RED_ABIERTA) leer_tramas();
			if (hay <= 0 || sitio <= 0) break;
		}
		if (red != RED_SALUDO && red != RED_ABIERTA) return;
		if (era_cerrada && !leido) {
			if (estado == EMPAREJAR) { // emparejada, o alguien falló el código: se cambia
				if (!sala[0] && cifrado) fallar(T("Ese código no valía", "That code didn't work", "コードが無効でした"), 0); else red = RED_ROTA;
			} else fallar(T("Conexión cortada", "Connection lost", "接続が切れました"), 0);
			return;
		}
		if (ahora() - ultimo_dato > (red == RED_SALUDO ? 20000 : 60000)) { fallar(T("Internet no responde", "The internet isn't responding", "インターネットの応答なし"), 0); return; }
		if (red == RED_ABIERTA && ahora() - ultimo_ping > 20000) { ultimo_ping = ahora(); marco(9, NULL, 0, NULL, 0); } // el puente contesta
		if (tx_n) {
			int n = tcp->write(con, tx, tx_n < 4096 ? tx_n : 4096);
			if (n > 0) { memmove(tx, tx + n, tx_n - n); tx_n -= n; }
			else if (n < 0 && n != NET_WRITE_BUSY && n != NET_WRITE_TIMEOUT) fallar(T("Conexión cortada: error", "Connection lost: error", "接続が切れました: エラー"), n);
		}
	} else if (red == RED_ROTA) {
		if (con) { TCPConnection* c = con; con = NULL; tcp->close(c); tcp->release(c); }
		parar_micro();
		vaciar = 1;
		red = RED_PAUSA;
		reintento = ahora() + (estado == EMPAREJAR ? 300 : 3000);
		avisar("");
		pasar_a(CONECTANDO);
	} else if (red == RED_PAUSA && ahora() > reintento) red = RED_LIBRE;
}

// ---------- Conversación ----------

static void interrumpir(void) {
	if (estado != PIENSA && estado != HABLA) return;
	enviar('X', NULL, 0);
	ignorar++;
	vaciar = 1;
	avisar("");
	pasar_a(LISTA);
}

static void subir_micro(int todo) {
	uint8_t b[512];
	while (cola_usado(&mic) >= (todo ? 1u : 256u)) {
		int n = 0;
		while (n < (int)sizeof b && cola_usado(&mic)) b[n++] = cola_sacar(&mic);
		enviar('A', b, n);
	}
}

#ifdef ORBOT_DEMO
#include <stdio.h>
static FILE* demo_voz;
static void demo_micro(void) { // en el simulador, un archivo hace de micrófono
	for (int i = 0; i < 490 && demo_voz; i++) { int c = fgetc(demo_voz); if (c == EOF) { fclose(demo_voz); demo_voz = NULL; } else { cola_meter(&mic, c); nivel_mic = abs(de_mulaw(c)) / 32768.0f; } }
}
#endif

static void empezar(void) {
	interrumpir();
	if (estado != LISTA) return;
	pedir_micro();
	if (permiso_mic == MIC_PIDIENDO) return;
	if (permiso_mic == MIC_NO) { avisar(T("Permite el micrófono en Ajustes", "Allow the microphone in Settings", "設定でマイクを許可してください")); return; }
	mic.sal = mic.ent;
	fin_voz = 0;
	avisar("");
#ifdef ORBOT_DEMO
	demo_voz = fopen(ORBOT_DEMO "/voz.mulaw", "rb");
	grabando = 1;
#else
	if (!pd->sound->setMicCallback(al_micro, NULL, kMicInputAutodetect)) { avisar(T("El micrófono no arranca", "The microphone won't start", "マイクを開始できません")); return; }
	grabando = 1;
#endif
	enviar('S', NULL, 0);
	turno_nuevo = seguir = 1;
	pasar_a(ESCUCHA);
}

static void terminar(void) {
	if (estado != ESCUCHA) return;
	parar_micro();
	subir_micro(1);
	enviar('E', NULL, 0);
	pasar_a(PIENSA);
}

static void otro_ordenador(void* ud) {
	if (!sala[0]) return;
	olvidar();
	if (red == RED_SALUDO || red == RED_ABIERTA) red = RED_ROTA;
}

static void dejar_turno(char tipo, const char* d, int n, const char* que) { // el ordenador contesta C y lo anterior se ignora
	parar_micro();
	enviar(tipo, (const uint8_t*)d, n);
	ignorar++;
	vaciar = 1;
	vaciar_charla();
	avisar(que);
	pasar_a(LISTA);
}

static int conectada(void) { return estado != CONECTANDO && estado != EMPAREJAR; }

static const char* titulo_nueva(char m) { return m == 'x' ? T("Charla nueva con Codex", "New chat with Codex", "Codexと新しい会話") : T("Charla nueva con Claude", "New chat with Claude", "Claudeと新しい会話"); }
static void charla_con(char m) {
	if (!conectada()) return;
	motor = m;
	dejar_turno('N', &m, 1, titulo_nueva(m));
}
static void callar_micro(void) {
	if (estado != ESCUCHA) return;
	parar_micro();
	enviar('X', NULL, 0);
	ignorar++;
	pasar_a(LISTA);
}
static void abrir_historial(void) {
	historial = sucio = 1;
	elegida = confirmar = 0;
	if (conectada()) pedir_historial();
}

static PDMenuItem *menu_texto, *menu_idiomas;
static void guardar_ajuste(const char* archivo, int v) {
	SDFile* f = pd->file->open(archivo, kFileWrite);
	if (f) { pd->file->write(f, v ? "1" : "0", 1); pd->file->close(f); }
}
static int leer_ajuste(const char* archivo, int v) {
	char c = 0;
	SDFile* f = pd->file->open(archivo, kFileReadData);
	if (f) { pd->file->read(f, &c, 1); pd->file->close(f); }
	return c ? c == '1' : v;
}

// El menú lo dibuja el sistema, que no siempre tiene letras japonesas
static const char* titulo_texto(void) { return T("Modo texto", "Text mode", "Text mode"); }

static const char* titulo_idiomas(void) { return T("Idiomas", "Languages", "Languages"); }
static int eligiendo, idioma_elegido; // la pantalla de idioma
static void abrir_idioma(void* ud) {
	if (red == RED_DIAG) return;
	callar_micro();
	historial = 0;
	eligiendo = sucio = 1;
	idioma_elegido = idioma;
}
static void cambiar_idioma(int v) {
	eligiendo = 0;
	if (v == idioma) return;
	interrumpir();
	idioma = v;
	SDFile* f = pd->file->open("idioma.txt", kFileWrite);
	if (f) { pd->file->write(f, idiomas[v].codigo, 2); pd->file->close(f); }
	pd->system->setMenuItemTitle(menu_texto, titulo_texto());
	pd->system->setMenuItemTitle(menu_idiomas, titulo_idiomas());
	motivo[0] = 0;
	avisar("");
	if (conectada()) enviar('I', idiomas[v].codigo, 2); // si no, se dirá al conectar
}

static void cambiar_modo(void* ud) {
	modo_texto = pd->system->getMenuItemValue(menu_texto);
	historial = eligiendo = 0;
	seguir = sucio = 1;
	guardar_ajuste("modo.txt", modo_texto);
}

// Filas: una charla nueva por cada IA, las guardadas y, al final, cambiar de ordenador.
static int filas_nuevas(void) { return conectada() ? (int)strlen(motores) : 0; }
static int filas(void) { return filas_nuevas() + (conectada() ? guardadas_n : 0) + 1; }

static void elegir(void) {
	int i = elegida, n = filas_nuevas();
	if (i == filas() - 1) {
		if (!confirmar) { confirmar = sucio = 1; return; }
		historial = 0;
		vaciar_charla();
		otro_ordenador(NULL);
		return;
	}
	historial = 0;
	if (i < n) { charla_con(motores[i]); return; }
	Guardada* g = &guardadas[i - n];
	char d[41] = { g->motor };
	memcpy(d + 1, g->id, strlen(g->id));
	dejar_turno('V', d, 1 + (int)strlen(g->id), T("Abriendo", "Opening", "開いています"));
	strcpy(abierta, g->titulo);
}

static int filas_giradas(float giro, int paso) { // una fila cada 24 grados
	static float resto;
	resto += giro;
	int k = (int)(resto / 24) + paso;
	resto -= (int)(resto / 24) * 24;
	if (k) sucio = 1;
	return k;
}

// ---------- Dibujo ----------

#define PUNTOS 96
#define VUELTA 6.2831853f
static LCDBitmap *manivela_globo, *manivela_texto;
static LCDBitmapTable* manivela_giro;
static float coseno[PUNTOS], seno[PUNTOS];

static void preparar_dibujo(void) {
	for (int i = 0; i < PUNTOS; i++) { float a = i * VUELTA / PUNTOS; coseno[i] = cosf(a); seno[i] = sinf(a); }
	const char* err = NULL;
	fuente = pd->graphics->loadFont("fuentes/Orbot", &err); // Roobert con tildes; la crea fuente.py
	if (!fuente) fuente = pd->graphics->loadFont("/System/Fonts/Roobert-11-Medium.pft", &err);
	fuente_grande = pd->graphics->loadFont("/System/Fonts/Roobert-24-Medium.pft", &err);
	fuente_chica = pd->graphics->loadFont("/System/Fonts/Roobert-10-Bold.pft", &err);
	manivela_globo = pd->graphics->loadBitmap("manivela/globo", &err);
	manivela_texto = pd->graphics->loadBitmap("manivela/texto", &err);
	manivela_giro = pd->graphics->loadBitmapTable("manivela/giro", &err);
}

static void disco(float cx, float cy, float radio, float onda, float t) { // onda: cuánto se deforma el borde
	if (onda < 0.002f) {
		int d = (int)(radio * 2 + 0.5f);
		pd->graphics->fillEllipse((int)(cx - d / 2.0f + 0.5f), (int)(cy - d / 2.0f + 0.5f), d, d, 0, 0, kColorBlack);
		return;
	}
	int p[PUNTOS * 2];
	for (int i = 0; i < PUNTOS; i++) {
		float th = i * VUELTA / PUNTOS;
		float r = radio * (1 + onda * (sinf(2 * th + t * 2.3f) + 0.8f * sinf(3 * th - t * 3.1f)));
		p[i * 2] = (int)(cx + coseno[i] * r + 0.5f);
		p[i * 2 + 1] = (int)(cy + seno[i] * r + 0.5f);
	}
	pd->graphics->fillPolygon(PUNTOS, p, kColorBlack, kPolygonFillNonZero);
}

// Cuando hablas, la bola es un círculo perfecto que late con tu voz; cuando responde la IA, late deformándose.
// Mientras piensa, se parte en dos que giran.
static void bola(float cx, float cy, float t) {
	static float radio = 16, onda = 0, hueco = 0, energia = 0, giro = 0, antes = 0;
	float dt = t - antes;
	if (dt < 0 || dt > 0.2f) dt = 0.033f;
	antes = t;
	float nivel = estado == ESCUCHA ? nivel_mic : estado == HABLA ? nivel_voz : 0;
	nivel = sqrtf(nivel) * 2.2f;
	if (nivel > 1) nivel = 1;
	energia += (nivel - energia) * (nivel > energia ? 0.55f : 0.18f);

	float r = 46 + 2 * sinf(t * 1.6f), o = 0, h = 0; // en reposo, respira
	if (estado == CONECTANDO || estado == EMPAREJAR) r = 16 + 4 * sinf(t * 3);
	if (estado == ESCUCHA) r = 44 + 46 * energia;
	if (estado == PIENSA) { r = 19; h = 27 + 5 * sinf(t * 3); }
	if (estado == HABLA) { r = 62 + 28 * energia; o = 0.01f + 0.035f * energia; }
	radio += (r - radio) * (estado == ESCUCHA ? 0.5f : 0.3f);
	onda = estado == ESCUCHA ? 0 : onda + (o - onda) * 0.25f;
	hueco += (h - hueco) * 0.2f;
	giro += dt * 4;

	float x = cosf(giro) * hueco, y = sinf(giro) * hueco;
	disco(cx + x, cy + y, radio, onda, t);
	if (hueco > 0.5f) disco(cx - x, cy - y, radio, onda, t);
}

static const char* recortar(const char* t, int ancho, char* en) { // en: 96 bytes
	int k = (int)strlen(t);
	if (medir(t, k) <= ancho) return t;
	if (k > 92) k = 92;
	while (k && ((t[k] & 0xc0) == 0x80 || medir(t, k) > ancho - 16)) k--;
	memcpy(en, t, k);
	strcpy(en + k, "…");
	return en;
}

static void centrado(LCDFont* f, const char* t, int y) {
	int n = (int)strlen(t);
	pd->graphics->setFont(f);
	int w = pd->graphics->getTextWidth(f, t, n, kUTF8Encoding, 0);
	pd->graphics->drawText(t, n, kUTF8Encoding, (400 - w) / 2, y);
}

static const char* texto_estado(void) {
	if (red == RED_NEGADA) return T("Permite la red en Ajustes", "Allow the network in Settings", "設定でネットワークを許可してください");
	if (estado == CONECTANDO) return pd->network->getStatus() == kWifiNotAvailable ? T("Sin WiFi: revisa Ajustes", "No Wi-Fi: check Settings", "Wi-Fiなし: 設定を確認してください") : motivo[0] ? motivo : T("Conectando", "Connecting", "接続中");
	if (estado == ESCUCHA) return T("Te escucho", "Listening", "聞いています");
	if (estado == HABLA) return "";
	if (aviso[0]) return aviso;
	if (estado == PIENSA) return T("Pensando", "Thinking", "考え中");
	return T("Mantén A para hablar", "Hold A to talk", "Aを押しながら話す");
}

// Abajo a la izquierda y en pequeño: la cruceta, con el brazo izquierdo lleno, abre el historial.
static int hay_pista(void) { return estado == LISTA && !aviso[0]; }
static void dibujar_pista(int y) {
	pd->graphics->fillRect(12, y, 5, 13, kColorBlack);
	pd->graphics->fillRect(8, y + 4, 13, 5, kColorBlack);
	pd->graphics->fillRect(13, y + 1, 3, 11, kColorWhite);
	pd->graphics->fillRect(13, y + 5, 7, 3, kColorWhite);
	const char* t = T("Historial", "History", "履歴");
	pd->graphics->setFont(idioma == JAPONES ? fuente : fuente_chica);
	pd->graphics->drawText(t, strlen(t), kUTF8Encoding, 25, idioma == JAPONES ? y - 4 : y);
	pd->graphics->setFont(fuente);
}

// Lo tuyo, a la derecha en negro; lo de la IA, a la izquierda en blanco y con su bola.
static void dibujar_charla(void) {
	int max = alto + 10 - ALTO_VISTA;
	if (max < 0) max = 0;
	if (seguir && bajada != max) {
		float d = max - bajada;
		bajada = d > ALTO_VISTA || d < 2 ? max : bajada + d * 0.4f;
		sucio = 1;
	}
	if (bajada > max) bajada = max;
	if (bajada < 0) bajada = 0;
	static int dibujada = -1;
	int b = (int)bajada;
	if (sucio || b != dibujada) {
		sucio = 0;
		dibujada = b;
		pd->graphics->clear(kColorWhite);
		pd->graphics->setFont(fuente);
		for (int i = 0; i < mensajes_n; i++) {
			Mensaje* m = &mensajes[i];
			int fin = i + 1 < mensajes_n ? mensajes[i + 1].linea : lineas_n;
			int y = lineas[m->linea].y - MARGEN - b + 6, h = (fin - m->linea) * ALTO_LINEA + MARGEN * 2 - 2, w = m->ancho + 20;
			if (y > ALTO_VISTA || y + h < 0) continue;
			int x = m->de == TU ? 386 - w : 30, j = m->linea;
			// de una burbuja muy alta solo se pinta el trozo visible
			int y0 = y < -40 ? -40 : y, y1 = y + h > ALTO_VISTA + 40 ? ALTO_VISTA + 40 : y + h;
			if (m->de == TU) pd->graphics->fillRoundRect(x, y0, w, y1 - y0, 9, kColorBlack);
			else {
				pd->graphics->drawRoundRect(x, y0, w, y1 - y0, 9, 2, kColorBlack);
				disco(15, y + 17, 7, 0, 0);
			}
			pd->graphics->setDrawMode(m->de == TU ? kDrawModeFillWhite : kDrawModeFillBlack);
			if (lineas[j].y - b < -ALTO_LINEA) j += (b - ALTO_LINEA - lineas[j].y) / ALTO_LINEA;
			for (; j < fin && lineas[j].y - b < ALTO_VISTA; j++)
				if (lineas[j].n) pd->graphics->drawText(charla + lineas[j].ini, lineas[j].n, kUTF8Encoding, x + 10, lineas[j].y - b + 6);
		}
		pd->graphics->setDrawMode(kDrawModeFillBlack);
		if (max) { int h = 200 * ALTO_VISTA / (alto + 10); if (h < 12) h = 12; pd->graphics->fillRect(393, 5 + (200 - h) * b / max, 3, h, kColorBlack); }
	}
	// Barra: qué está pasando, siempre a la vista
	static float pulso;
	float nivel = estado == ESCUCHA ? nivel_mic : estado == HABLA ? nivel_voz : 0;
	pulso += (sqrtf(nivel) * 2 - pulso) * 0.4f;
	float r = estado == ESCUCHA ? 4 + 6 * pulso : estado == HABLA ? 7 + 4 * pulso : 6;
	if (estado == PIENSA) r = 5 + 2 * sinf((ahora() % 1000000) / 160.0f);
	if (r > 11) r = 11;
	pd->graphics->fillRect(0, ALTO_VISTA, 400, 240 - ALTO_VISTA, kColorWhite);
	pd->graphics->fillRect(0, ALTO_VISTA, 400, 1, kColorBlack);
	const char *t = estado == HABLA ? T("B para callar", "B to stop", "Bで停止") : texto_estado(), *n = nombre(motor);
	if (hay_pista()) { dibujar_pista(220); centrado(fuente, t, 215); }
	else {
		char corto[96];
		t = recortar(t, 280, corto);
		disco(15, 226, r, 0, 0);
		pd->graphics->setFont(fuente);
		pd->graphics->drawText(t, strlen(t), kUTF8Encoding, 32, 215);
	}
	if (conectada() && strlen(motores) > 1) pd->graphics->drawText(n, strlen(n), kUTF8Encoding, 386 - medir(n, (int)strlen(n)), 215);
}

static void dibujar_historial(void) {
	enum { ALTO_FILA = 48, VISIBLES = 5 };
	static int primera;
	int total = filas(), n = filas_nuevas();
	if (elegida >= total) elegida = total - 1;
	if (elegida < 0) elegida = 0;
	if (elegida < primera) primera = elegida;
	if (elegida >= primera + VISIBLES) primera = elegida - VISIBLES + 1;
	if (!sucio) return;
	sucio = 0;
	pd->graphics->clear(kColorWhite);
	pd->graphics->setFont(fuente);
	for (int f = primera; f < total && f < primera + VISIBLES; f++) {
		char detalle[64] = "";
		const char* titulo;
		int y = (f - primera) * ALTO_FILA;
		if (f < n) {
			titulo = titulo_nueva(motores[f]);
			if (f == n - 1 && cargando) strcat(detalle, T("Cargando el historial", "Loading history", "履歴を読み込み中"));
			else if (f == n - 1 && !guardadas_n) strcat(detalle, T("Aún no hay charlas guardadas", "No saved chats yet", "保存された会話はまだありません"));
		} else if (f < total - 1) {
			Guardada* g = &guardadas[f - n];
			titulo = g->titulo;
			strcat(detalle, nombre(g->motor));
			strcat(detalle, " · "); strcat(detalle, g->carpeta);
			strcat(detalle, " · "); strcat(detalle, g->cuando);
		} else {
			titulo = confirmar ? T("¿Seguro? Pulsa A otra vez", "Sure? Press A again", "よろしいですか？もう一度Aを押す") : T("Conectar con otro ordenador", "Connect to another computer", "別のPCに接続");
			strcat(detalle, confirmar ? T("Se olvidará el de ahora", "The current one will be forgotten", "今の接続は解除されます") : conectada() ? "" : T("El de ahora no responde", "The current one isn't responding", "今のPCは応答していません"));
		}
		if (f == elegida) pd->graphics->fillRoundRect(4, y + 2, 384, ALTO_FILA - 4, 9, kColorBlack);
		pd->graphics->setDrawMode(f == elegida ? kDrawModeFillWhite : kDrawModeFillBlack);
		int k = (int)strlen(titulo), d = (int)strlen(detalle);
		char corto[96];
		titulo = recortar(titulo, 364, corto);
		k = (int)strlen(titulo);
		pd->graphics->drawText(titulo, k, kUTF8Encoding, 14, y + (d ? 4 : 14));
		if (d) pd->graphics->drawText(detalle, d, kUTF8Encoding, 14, y + 24);
	}
	pd->graphics->setDrawMode(kDrawModeFillBlack);
	if (total > VISIBLES) { int h = 228 * VISIBLES / total; if (h < 12) h = 12; pd->graphics->fillRect(393, 6 + (228 - h) * primera / (total - VISIBLES), 3, h, kColorBlack); }
}

static void dibujar_idioma(void) {
	enum { ALTO_FILA = 44, ARRIBA = 58, VISIBLES = 4 };
	if (!sucio) return;
	sucio = 0;
	int primera = idioma_elegido < VISIBLES ? 0 : idioma_elegido - VISIBLES + 1;
	pd->graphics->clear(kColorWhite);
	pd->graphics->setFont(fuente_grande);
	pd->graphics->drawText(titulo_idiomas(), strlen(titulo_idiomas()), kUTF8Encoding, 14, 12);
	pd->graphics->setFont(fuente);
	for (int i = primera; i < IDIOMAS && i < primera + VISIBLES; i++) {
		int y = ARRIBA + (i - primera) * ALTO_FILA, n = (int)strlen(idiomas[i].nombre);
		if (i == idioma_elegido) pd->graphics->fillRoundRect(4, y, 392, ALTO_FILA - 4, 9, kColorBlack);
		pd->graphics->setDrawMode(i == idioma_elegido ? kDrawModeFillWhite : kDrawModeFillBlack);
		pd->graphics->drawText(idiomas[i].nombre, n, kUTF8Encoding, 14, y + 9);
		if (i == idioma) pd->graphics->fillEllipse(372, y + 15, 10, 10, 0, 0, i == idioma_elegido ? kColorWhite : kColorBlack); // el de ahora
	}
	pd->graphics->setDrawMode(kDrawModeFillBlack);
}

// El indicador oficial de Playdate (CoreLibs/ui/crankIndicator.lua, solo para Lua), con sus mismos dibujos y ritmo.
// Sale al entrar en el chat y se va al girar la manivela o tras dos vueltas de la animación.
enum { CUADROS_TEXTO = 14, CUADROS_GIRO = 12, CUADROS_AVISO = CUADROS_TEXTO + CUADROS_GIRO * 3 };
static int manivela_desde, manivela_viva;

static void dibujar_manivela(void) {
	if (!manivela_viva) return;
	int c = (ahora() - manivela_desde) / 50;
	sucio = 1; // repinta lo de debajo, también al quitarlo
	if (c >= CUADROS_AVISO * 2) { manivela_viva = 0; return; }
	c %= CUADROS_AVISO;
	pd->graphics->setDrawMode(kDrawModeCopy);
	if (manivela_globo) pd->graphics->drawBitmap(manivela_globo, 400 - 88, 210 - 26, kBitmapUnflipped);
	LCDBitmap* b = c < CUADROS_TEXTO ? manivela_texto : manivela_giro ? pd->graphics->getTableBitmap(manivela_giro, (c - CUADROS_TEXTO) % CUADROS_GIRO) : NULL;
	int w = c < CUADROS_TEXTO ? 56 : 52, h = c < CUADROS_TEXTO ? 32 : 38;
	if (b) pd->graphics->drawBitmap(b, 400 - 88 + (76 - w) / 2, 210 - 26 + (52 - h) / 2, kBitmapUnflipped);
	pd->graphics->setDrawMode(kDrawModeFillBlack);
}

static int viendo_texto(void) { return !historial && !eligiendo && red != RED_DIAG && estado != EMPAREJAR && mensajes_n && modo_texto; }

static void dibujar(void) {
	static int previa = -1;
	int vista = eligiendo ? 3 : historial ? 2 : viendo_texto();
	if (vista != previa) {
		sucio = 1;
		previa = vista;
		manivela_viva = vista == 1;
		manivela_desde = ahora();
	}
	pd->graphics->setDrawMode(kDrawModeFillBlack);
	if (vista == 3) { dibujar_idioma(); return; }
	if (vista == 2) { dibujar_historial(); return; }
	if (vista == 1) { dibujar_charla(); dibujar_manivela(); return; }
	pd->graphics->clear(kColorWhite);
	if (red == RED_DIAG) {
		WifiStatus w = pd->network->getStatus();
		centrado(fuente, w == kWifiConnected ? T("WiFi conectada", "Wi-Fi connected", "Wi-Fi接続済み") : w == kWifiNotAvailable ? T("WiFi no disponible", "Wi-Fi not available", "Wi-Fiは使えません") : T("WiFi sin conectar", "Wi-Fi not connected", "Wi-Fi未接続"), 8);
		for (int i = 0; i < PRUEBAS; i++) {
			const char* textos[] = { T("bien", "OK", "OK"), "", T("probando", "testing", "確認中"), T("sin permiso", "not allowed", "許可なし"), T("no responde", "timed out", "時間切れ"), T("sin respuesta", "no answer", "応答なし") };
			char r[64], ms[64];
			int e = prueba[i].res, y = 78 + i * 40;
			con_numero(r, e < 0 ? "error" : textos[e], e < 0 ? e : 0);
			pd->graphics->drawText(prueba[i].nombre, strlen(prueba[i].nombre), kUTF8Encoding, 16, y);
			pd->graphics->drawText(r, strlen(r), kUTF8Encoding, 218, y);
			if (e == D_PENDIENTE || e == D_PROBANDO) continue;
			con_numero(ms, "", prueba[i].ms);
			strcat(ms, " ms");
			pd->graphics->drawText(ms, strlen(ms), kUTF8Encoding, 315, y);
		}
		centrado(fuente, diag_i < PRUEBAS ? T("Comprobando la red", "Checking the network", "ネットワークを確認中") : T("Listo. B para volver", "Done. B to go back", "完了。Bで戻る"), 212);
		return;
	}
	bola(200, estado == EMPAREJAR ? 62 : 104, (ahora() % 1000000) / 1000.0f);
	const char* pie = texto_estado();
	if (estado == CONECTANDO && red != RED_NEGADA) { centrado(fuente, pie, 188); pie = diag_pedido ? T("Un momento", "One moment", "お待ちください") : T("A para comprobar la red", "A to check the network", "Aでネットワークを確認"); }
	if (estado == EMPAREJAR) { centrado(fuente_grande, codigo, 130); pie = T("Escríbelo en Orbot, en tu ordenador", "Type it in Orbot on your computer", "PCのOrbotに入力してください"); }
	char corto[96];
	centrado(fuente, recortar(pie, 384, corto), 212);
	if (hay_pista()) dibujar_pista(217);
}

// ---------- Bucle ----------

#ifdef ORBOT_DEMO
static float demo_giro;
static int demo_fin, demo_libre;
static void demo(PDButtons* dado, PDButtons* suelto) { // guion: h historial, b/s bajar/subir, a, v volver, g hablar, G hablar sin esperar, n nueva, i pantalla de idioma, l izquierda, t texto, r/f manivela, . esperar
	static int paso = 0, cuando = 0, foto = 0, ultimo = -1, i = 0;
	const char* guion = getenv("ORBOT_GUION") ? getenv("ORBOT_GUION") : "g";
	if (estado == CONECTANDO && motivo[0] && red != RED_DIAG && getenv("ORBOT_DIAG")) *dado |= kButtonA;
	demo_giro = 0;
	if (paso == 0 && (estado == LISTA || demo_libre || getenv("ORBOT_SIN_RED")) && permiso_mic != MIC_PIDIENDO && !cargando && (!aviso[0] || demo_libre) && !getenv("ORBOT_QUIETO") && ahora() > cuando) {
		cuando = ahora() + 700;
		switch (guion[i]) {
			case 0: paso = 9; demo_fin = 1; break;
			case 'h': abrir_historial(); i++; break;
			case 'b': *dado |= kButtonDown; i++; break;
			case 's': *dado |= kButtonUp; i++; break;
			case 'a': *dado |= kButtonA; i++; break;
			case 'v': *dado |= kButtonB; i++; break;
			case 'n': charla_con(motor); i++; break;
			case 'i': abrir_idioma(NULL); i++; break;
			case 'l': *dado |= kButtonLeft; i++; break;
			case 't': cambiar_modo(NULL); i++; break;
			case 'r': demo_giro = -120; i++; break;
			case 'f': demo_giro = 120; i++; break;
			case 'G': demo_libre = 1; // sin esperar la respuesta
			case 'g': *dado |= kButtonA; paso = 1; i++; break;
			default: i++;
		}
	}
	else if (paso == 1 && estado == ESCUCHA && !demo_voz) { *suelto |= kButtonA; paso = demo_libre ? 0 : 2; cuando = ahora() + 500; }
	else if (paso == 2 && ahora() > cuando && estado == LISTA) { paso = 0; cuando = ahora() + 600; }
	int clave = eligiendo ? 7 : historial ? 8 : viendo_texto() ? 9 : (int)estado;
	int cada = getenv("ORBOT_FOTO_MS") ? atoi(getenv("ORBOT_FOTO_MS")) : 700;
	if (clave != ultimo || ahora() / cada != foto) {
		foto = ahora() / cada; ultimo = clave;
		char n[256]; snprintf(n, sizeof n, ORBOT_DEMO "/foto-%d-%06d.pbm", clave, ahora() % 1000000);
		FILE* f = fopen(n, "wb"); if (!f) return;
		fprintf(f, "P4\n400 240\n");
		uint8_t* m = pd->graphics->getDisplayFrame();
		for (int y = 0; m && y < 240; y++) for (int x = 0; x < 50; x++) fputc(~m[y * LCD_ROWSIZE + x] & 255, f);
		fclose(f);
	}
}
#endif

static int actualizar(void* ud) {
	PDButtons puesto, dado, suelto;
	pd->system->getButtonState(&puesto, &dado, &suelto);
#ifdef ORBOT_DEMO
	demo(&dado, &suelto);
	if (estado == ESCUCHA) demo_micro();
#endif
	atender_red();

	if (red == RED_DIAG) {
		if ((dado & kButtonB) && diag_i >= PRUEBAS) red = RED_LIBRE;
		historial = eligiendo = 0;
		dado = 0;
	}
	float giro = pd->system->getCrankChange();
#ifdef ORBOT_DEMO
	giro = demo_giro;
#endif
	if (historial || eligiendo) {
		int k = filas_giradas(giro, (dado & kButtonDown ? 1 : 0) - (dado & kButtonUp ? 1 : 0));
		if (eligiendo) {
			idioma_elegido += k;
			if (idioma_elegido < 0) idioma_elegido = 0;
			if (idioma_elegido >= IDIOMAS) idioma_elegido = IDIOMAS - 1;
			if (dado & kButtonA) cambiar_idioma(idioma_elegido);
			else if (dado & (kButtonB | kButtonLeft)) eligiendo = 0;
			dado = 0;
		} else if (k) { elegida += k; confirmar = 0; }
		if (dado & kButtonA) elegir();
		else if (dado & (kButtonB | kButtonLeft)) historial = 0;
		dado = puesto = 0;
		giro = 0;
	}
	if ((dado & kButtonLeft) && red != RED_DIAG && estado != ESCUCHA && estado != EMPAREJAR) { abrir_historial(); dado = 0; }
	if ((dado & kButtonA) && estado == CONECTANDO) diag_pedido = 1;
	if (dado & kButtonA) empezar();
	if (estado == ESCUCHA) {
		subir_micro(0);
		if ((suelto & kButtonA) || ahora() - desde > 85000) terminar();
	}
	if (dado & kButtonB) interrumpir();

	int flecha = (puesto & kButtonDown ? 8 : 0) - (puesto & kButtonUp ? 8 : 0);
	if (viendo_texto() && (giro != 0 || flecha)) {
		if (giro != 0) { manivela_viva = 0; sucio = 1; }
		bajada += giro * 0.8f + flecha;
		seguir = bajada >= alto + 10 - ALTO_VISTA - 4;
	}

	if (estado == LISTA && aviso[0] && ahora() - desde > 4000) avisar("");
	if (estado == PIENSA && sonando) pasar_a(HABLA);
	if ((estado == PIENSA || estado == HABLA) && fin_voz && !sonando && !vaciar && !cola_usado(&voz)) { avisar(""); pasar_a(LISTA); }
	if (estado == PIENSA && ahora() - desde > 330000) red = RED_ROTA;

	static int despierta = -1;
	int activa = estado == ESCUCHA || estado == PIENSA || estado == HABLA || estado == EMPAREJAR;
	if (activa != despierta) pd->system->setAutoLockDisabled(despierta = activa);

	dibujar();
	return 1;
}

static void cargar_ajustes(void) {
	char b[96];
	uint8_t d[96] = { 0 };
	SDFile* f = pd->file->open("servidor.txt", kFileRead | kFileReadData); // dirección del puente; la carpeta Data manda
	if (f) {
		int n = pd->file->read(f, b, sizeof b - 1);
		pd->file->close(f);
		b[n > 0 ? n : 0] = 0;
		char* dos = strchr(b, ':');
		if (dos) { *dos = 0; puerto = atoi(dos + 1); }
		b[strcspn(b, "\r\n ")] = 0;
		b[sizeof servidor - 1] = 0;
		strcpy(servidor, b);
	}
	modo_texto = leer_ajuste("modo.txt", 0);
	idioma = leer_ajuste("ingles.txt", 1) ? INGLES : ESPANOL; // el de la 0.8
	f = pd->file->open("idioma.txt", kFileReadData);
	if (f) {
		int n = pd->file->read(f, b, 2);
		pd->file->close(f);
		for (int i = 0; i < IDIOMAS; i++) if (n == 2 && !memcmp(b, idiomas[i].codigo, 2)) idioma = i;
	}
	f = pd->file->open("semilla.bin", kFileReadData);
	if (f) { pd->file->read(f, d, 32); pd->file->close(f); mezclar(d, 32); }
	f = pd->file->open("pareja.bin", kFileReadData);
	if (f) {
		if (pd->file->read(f, d, 96) == 96) { memcpy(clave_mac, d, 32); memcpy(sala, d + 32, 32); memcpy(ficha, d + 64, 32); }
		pd->file->close(f);
	}
}

#ifdef _WINDLL
__declspec(dllexport)
#endif
int eventHandler(PlaydateAPI* playdate, PDSystemEvent evento, uint32_t arg) {
	if (evento == kEventInit) {
		pd = playdate;
		preparar_dibujo();
		cargar_ajustes();
		pd->display->setRefreshRate(30);
		pd->sound->addSource(al_altavoz, NULL, 0);
		menu_texto = pd->system->addCheckmarkMenuItem(titulo_texto(), modo_texto, cambiar_modo, NULL);
		menu_idiomas = pd->system->addMenuItem(titulo_idiomas(), abrir_idioma, NULL);
		pd->system->setUpdateCallback(actualizar, NULL);
	} else if (evento == kEventLock || evento == kEventTerminate) {
		if (estado == ESCUCHA) callar_micro(); else interrumpir();
		if (evento == kEventTerminate) { parar_micro(); if (con) { pd->network->tcp->close(con); con = NULL; } }
	}
	return 0;
}
