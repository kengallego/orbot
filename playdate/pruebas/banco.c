// Ejecuta src/main.c fuera de la consola: red real, audio en otro hilo y capturas PBM. Ver pruebas/banco.sh
#include <arpa/inet.h>
#include <netdb.h>
#include <openssl/ssl.h>
#include <errno.h>
#include <fcntl.h>
#include <pthread.h>
#include <stdio.h>
#include <sys/ioctl.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>
#include "../src/main.c"

static uint8_t pantalla[240 * LCD_ROWSIZE];
static char letrero[40000];
static AudioSourceFunction* altavoz;
static PDCallbackFunction* bucle;
static int corte, fd = -1;
static SSL* ssl;
static char a_donde[64];
static int a_puerto, a_tls;
static TCPOpenCallback* al_abrirse;
static TCPConnectionCallback* cierre;
static FILE* sonido;

static unsigned reloj(void) {
	static time_t s0;
	struct timespec t;
	clock_gettime(CLOCK_MONOTONIC, &t);
	if (!s0) s0 = t.tv_sec - 1;
	return (unsigned)((t.tv_sec - s0) * 1000 + t.tv_nsec / 1000000);
}

// Pantalla: polígonos, tramas y la letra de la app de verdad (glifos.h lo crea banco.sh).
#include "glifos.h"
static void punto(int x, int y, int c) {
	if (x < 0 || y < 0 || x > 399 || y > 239) return;
	uint8_t* b = &pantalla[y * LCD_ROWSIZE + x / 8];
	int m = 0x80 >> (x & 7);
	if (c) *b |= m; else *b &= ~m;
}
static void g_clear(LCDColor c) { memset(pantalla, c == kColorWhite ? 255 : 0, sizeof pantalla); letrero[0] = 0; }
static void g_poli(int n, int* p, LCDColor c, LCDPolygonFillRule r) {
	for (int y = 0; y < 240; y++) for (int x = 0; x < 400; x++) {
		int d = 0;
		for (int i = 0, j = n - 1; i < n; j = i++)
			if ((p[i*2+1] > y) != (p[j*2+1] > y) && x < (float)(p[j*2] - p[i*2]) * (y - p[i*2+1]) / (p[j*2+1] - p[i*2+1]) + p[i*2]) d = !d;
		if (d) punto(x, y, c <= 3 ? c == kColorWhite : (((uint8_t*)c)[y & 7] >> (7 - (x & 7))) & 1);
	}
}
static void g_rect(int x, int y, int w, int h, LCDColor c) { for (int j = y; j < y + h; j++) for (int i = x; i < x + w; i++) punto(i, j, c == kColorWhite); }
static void g_aro(int x, int y, int w, int h, int l, float a, float b, LCDColor c) {
	float r = w / 2.0f, cx = x + r, cy = y + r;
	for (int j = y; j < y + h; j++) for (int i = x; i < x + w; i++) { float d = hypotf(i + .5f - cx, j + .5f - cy); if (d <= r && d > r - l) punto(i, j, c == kColorWhite); }
}
static int puesta; // la letra en uso: posición en letras
static LCDFont* g_fuente(const char* p, const char** e) { return (LCDFont*)(size_t)(strstr(p, "24") ? 2 : strstr(p, "10") ? 3 : 1); }
static void g_setf(LCDFont* f) { puesta = (int)(size_t)f - 1; }
static const Glifo* glifo(int f, const char** t, const char* fin) { // siguiente carácter UTF-8
	uint8_t c = *(*t)++;
	int u = c < 0x80 ? c : c < 0xe0 ? c & 31 : c & 15;
	while (*t < fin && (**t & 0xc0) == 0x80) u = u << 6 | (*(*t)++ & 63);
	int a = 0, b = letras[f].n;
	while (a < b) { int m = (a + b) / 2; if (letras[f].g[m].u < u) a = m + 1; else b = m; }
	if (a < letras[f].n && letras[f].g[a].u == u) return &letras[f].g[a];
	printf("sin letra: U+%04X\n", u);
	return letras[f].g;
}
static int g_ancho(LCDFont* l, const void* v, size_t n, PDStringEncoding e, int k) {
	int w = 0, f = (int)(size_t)l - 1;
	for (const char *t = v, *fin = t + n; t < fin; ) w += glifo(f, &t, fin)->ancho + letras[f].sep;
	return w;
}
static LCDBitmapDrawMode modo_dibujo;
static int g_texto(const void* v, size_t n, PDStringEncoding e, int x, int y) {
	strncat(letrero, v, n); strcat(letrero, " | ");
	for (const char *t = v, *fin = t + n; t < fin; ) {
		const Glifo* g = glifo(puesta, &t, fin);
		int w = letras[puesta].w, h = letras[puesta].h;
		for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) if (g->filas[j] >> (w - 1 - i) & 1) punto(x + i, y + j, modo_dibujo == kDrawModeFillWhite);
		x += g->ancho + letras[puesta].sep;
	}
	return 0;
}
static int en_redondo(int i, int j, int w, int h, int r) {
	int dx = i < r ? r - i : i >= w - r ? i - (w - r - 1) : 0, dy = j < r ? r - j : j >= h - r ? j - (h - r - 1) : 0;
	return i >= 0 && j >= 0 && i < w && j < h && dx * dx + dy * dy <= r * r;
}
static void g_redondo(int x, int y, int w, int h, int r, LCDColor c) { for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) if (en_redondo(i, j, w, h, r)) punto(x + i, y + j, c == kColorWhite); }
static void g_marco(int x, int y, int w, int h, int r, int l, LCDColor c) { for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) if (en_redondo(i, j, w, h, r) && !en_redondo(i - l, j - l, w - 2 * l, h - 2 * l, r - l)) punto(x + i, y + j, c == kColorWhite); }
static void g_elipse(int x, int y, int w, int h, float a, float b, LCDColor c) {
	float r = w / 2.0f;
	for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) if (hypotf(i + .5f - r, j + .5f - r) <= r) punto(x + i, y + j, c == kColorWhite);
}
static LCDBitmap* g_bitmap(const char* p, const char** e) { return (LCDBitmap*)(strstr(p, "globo") ? &manivela[0] : &manivela[1]); }
static LCDBitmapTable* g_tabla(const char* p, const char** e) { return (LCDBitmapTable*)1; }
static LCDBitmap* g_cuadro(LCDBitmapTable* t, int i) { return (LCDBitmap*)&manivela[2 + i]; }
static void g_pegar(LCDBitmap* b, int x, int y, LCDBitmapFlip f) {
	const Dibujo* d = (const Dibujo*)b;
	for (int j = 0; j < d->h; j++) for (int i = 0; i < d->w; i++) { char c = d->p[j * d->w + i]; if (c != ' ') punto(x + i, y + j, c == '.'); }
}
static LCDBitmapDrawMode g_modo(LCDBitmapDrawMode m) { LCDBitmapDrawMode a = modo_dibujo; modo_dibujo = m; return a; }
static uint8_t* g_frame(void) { return pantalla; }

// Red: sockets reales sin bloqueo y escrituras parciales, como en la consola.
static enum accessReply t_acc(const char* s, int p, bool l, const char* m, AccessRequestCallback* cb, void* u) { cb(true, u); return kAccessAsk; }
static TCPConnection* t_new(const char* s, int p, bool l) { corte = 0; snprintf(a_donde, sizeof a_donde, "%s", s); a_puerto = p; a_tls = l; fd = socket(AF_INET, SOCK_STREAM, 0); return (TCPConnection*)1; }
static void t_rel(TCPConnection* c) {}
static void t_int(TCPConnection* c, int n) {}
static void t_cie(TCPConnection* c, TCPConnectionCallback* f) { cierre = f; }
static PDNetErr t_open(TCPConnection* c, TCPOpenCallback* f, void* u) { al_abrirse = f; return NET_OK; }
static PDNetErr t_close(TCPConnection* c) { if (ssl) SSL_free(ssl); ssl = NULL; if (fd >= 0) close(fd); fd = -1; return NET_OK; }
static size_t t_hay(TCPConnection* c) { int n = 0; char b; if (ssl) { SSL_peek(ssl, &b, 1); return SSL_pending(ssl); } ioctl(fd, FIONREAD, &n); return n; }
static PDNetErr t_err(TCPConnection* c) { return NET_OK; }
static int t_read(TCPConnection* c, void* b, size_t n) { return ssl ? SSL_read(ssl, b, (int)n) : (int)read(fd, b, n); }
static int t_write(TCPConnection* c, const void* b, size_t n) {
	if (n > 700) n = 700;
	if (ssl) { int r = SSL_write(ssl, b, (int)n); return r > 0 ? r : SSL_get_error(ssl, r) == SSL_ERROR_WANT_WRITE ? NET_WRITE_BUSY : NET_WRITE_ERROR; }
	int r = (int)write(fd, b, n);
	return r < 0 ? (errno == EAGAIN ? NET_WRITE_BUSY : NET_WRITE_ERROR) : r;
}
static void red_falsa(void) {
	if (al_abrirse) {
		TCPOpenCallback* f = al_abrirse;
		al_abrirse = NULL;
		char p[8];
		snprintf(p, sizeof p, "%d", a_puerto);
		struct addrinfo pista = { .ai_family = AF_INET, .ai_socktype = SOCK_STREAM }, *dir = NULL;
		int r = getaddrinfo(a_donde, p, &pista, &dir);
		if (!r) { r = connect(fd, dir->ai_addr, dir->ai_addrlen); freeaddrinfo(dir); }
		if (!r && a_tls) {
			SSL_CTX* x = SSL_CTX_new(TLS_client_method());
			SSL_CTX_set_default_verify_paths(x);
			SSL_CTX_set_verify(x, SSL_VERIFY_PEER, NULL);
			SSL_CTX_set_mode(x, SSL_MODE_ENABLE_PARTIAL_WRITE | SSL_MODE_ACCEPT_MOVING_WRITE_BUFFER);
			ssl = SSL_new(x);
			SSL_CTX_free(x);
			SSL_set_fd(ssl, fd);
			SSL_set_tlsext_host_name(ssl, a_donde);
			SSL_set1_host(ssl, a_donde);
			r = SSL_connect(ssl) != 1;
		}
		fcntl(fd, F_SETFL, O_NONBLOCK);
		f((TCPConnection*)1, r ? NET_READ_ERROR : NET_OK, NULL);
	} else if (fd >= 0 && !corte && (red == RED_SALUDO || red == RED_ABIERTA)) {
		char b;
		if (recv(fd, &b, 1, MSG_PEEK) == 0) { corte = 1; cierre((TCPConnection*)1, NET_CONNECTION_CLOSED); }
	}
}
static WifiStatus n_est(void) { return kWifiConnected; }

static SDFile* f_open(const char* p, FileOptions m) { char b[300]; snprintf(b, sizeof b, ORBOT_DEMO "/%s", p); return (SDFile*)fopen(b, m & kFileWrite ? "wb" : "rb"); }
static int f_read(SDFile* f, void* b, unsigned n) { return (int)fread(b, 1, n, (FILE*)f); }
static int f_write(SDFile* f, const void* b, unsigned n) { return (int)fwrite(b, 1, n, (FILE*)f); }
static int f_close(SDFile* f) { return fclose((FILE*)f); }
static void s_upd(PDCallbackFunction* f, void* u) { bucle = f; }
static void s_bot(PDButtons* a, PDButtons* b, PDButtons* c) { *a = *b = *c = 0; }
static float s_giro(void) { return 0; }
static unsigned s_epoca(unsigned* ms) { if (ms) *ms = 0; return (unsigned)time(NULL); }
static void s_perif(PDPeripherals p) {}
static void s_acel(float* x, float* y, float* z) { *x = arc4random() / 1e9f; *y = arc4random() / 1e9f; *z = 1; }
static float s_seg(void) { return reloj() / 1000.0f; }
static int f_borrar(const char* p, int r) { char b[300]; snprintf(b, sizeof b, ORBOT_DEMO "/%s", p); return unlink(b); }
static void s_lock(int n) {}
static PDMenuItem* s_menu(const char* t, PDMenuItemCallbackFunction* f, void* u) { printf("menú: %s\n", t); return NULL; }
static PDMenuItem* s_marca(const char* t, int v, PDMenuItemCallbackFunction* f, void* u) { printf("menú: %s\n", t); return NULL; }
static int s_valor(PDMenuItem* m) { return !modo_texto; }
static void s_titulo(PDMenuItem* m, const char* t) { printf("menú: %s\n", t); }
static void d_rate(float r) {}
static SoundSource* a_add(AudioSourceFunction* f, void* c, int e) { altavoz = f; return NULL; }
static int a_mic(RecordCallback* f, void* c, enum MicSource s) { return 1; }

static AccessRequestCallback* mic_pendiente;
static enum accessReply a_permiso(const char* m, AccessRequestCallback* f, void* u) { mic_pendiente = f; printf("pide micrófono: %s\n", m); return kAccessAsk; }

static void* hilo(void* u) { // 256 muestras cada 5,8 ms, como la consola
	int16_t i[256], d[256];
	struct timespec t, n;
	clock_gettime(CLOCK_MONOTONIC, &t);
	for (;;) {
		if (altavoz(NULL, i, d, 256)) fwrite(i, 2, 256, sonido);
		t.tv_nsec += 5804988;
		if (t.tv_nsec >= 1000000000) { t.tv_nsec -= 1000000000; t.tv_sec++; }
		clock_gettime(CLOCK_MONOTONIC, &n);
		long us = (t.tv_sec - n.tv_sec) * 1000000 + (t.tv_nsec - n.tv_nsec) / 1000;
		if (us > 0) usleep((unsigned)us);
	}
}

int main(void) {
	struct playdate_graphics g = { .clear = g_clear, .fillPolygon = g_poli, .fillRect = g_rect, .drawEllipse = g_aro, .loadFont = g_fuente, .setFont = g_setf, .getTextWidth = g_ancho, .drawText = g_texto, .fillEllipse = g_elipse, .loadBitmap = g_bitmap, .loadBitmapTable = g_tabla, .getTableBitmap = g_cuadro, .drawBitmap = g_pegar, .fillRoundRect = g_redondo, .drawRoundRect = g_marco, .setDrawMode = g_modo, .getDisplayFrame = g_frame };
	struct playdate_tcp t = { .requestAccess = t_acc, .newConnection = t_new, .release = t_rel, .setConnectTimeout = t_int, .setReadTimeout = t_int, .setReadBufferSize = t_int, .setConnectionClosedCallback = t_cie, .open = t_open, .close = t_close, .getError = t_err, .getBytesAvailable = t_hay, .read = t_read, .write = t_write };
	struct playdate_network n = { .tcp = &t, .getStatus = n_est };
	struct playdate_file f = { .open = f_open, .read = f_read, .write = f_write, .close = f_close, .unlink = f_borrar };
	struct playdate_sys s = { .setUpdateCallback = s_upd, .getButtonState = s_bot, .getCrankChange = s_giro, .setAutoLockDisabled = s_lock, .addMenuItem = s_menu, .addCheckmarkMenuItem = s_marca, .setMenuItemTitle = s_titulo, .getMenuItemValue = s_valor, .getCurrentTimeMilliseconds = reloj, .getSecondsSinceEpoch = s_epoca, .setPeripheralsEnabled = s_perif, .getAccelerometer = s_acel, .getElapsedTime = s_seg };
	struct playdate_display d = { .setRefreshRate = d_rate };
	struct playdate_sound a = { .addSource = a_add, .setMicCallback = a_mic, .requestMicAccess = a_permiso };
	PlaydateAPI api = { .system = &s, .file = &f, .graphics = &g, .display = &d, .sound = &a, .network = &n };
	sonido = fopen(ORBOT_DEMO "/respuesta.pcm", "wb");
	eventHandler(&api, kEventInit, 0);
	pthread_t h;
	pthread_create(&h, NULL, hilo, NULL);
	const char* nombres[] = { "CONECTANDO", "EMPAREJAR", "LISTA", "ESCUCHA", "PIENSA", "HABLA" };
	static char previo[40000];
	int fin = 0;
	while (reloj() < (getenv("ORBOT_QUIETO") ? 150000 : 180000) && !fin) {
		unsigned t0 = reloj();
		red_falsa();
		if (mic_pendiente) { AccessRequestCallback* f = mic_pendiente; mic_pendiente = NULL; f(!getenv("ORBOT_SIN_MICRO"), NULL); }
		letrero[0] = 0;
		bucle(NULL);
		if (letrero[0] && strcmp(previo, letrero)) {
			strcpy(previo, letrero);
			printf("%6u ms  %-10s %s\n", t0, eligiendo ? "IDIOMA" : historial ? "HISTORIAL" : viendo_texto() ? "TEXTO" : nombres[estado], letrero);
			fflush(stdout);
		}
		if (demo_fin) fin = 1;
		int queda = 33 - (int)(reloj() - t0);
		if (queda > 0) usleep(queda * 1000);
	}
	fflush(sonido);
	return !fin;
}
