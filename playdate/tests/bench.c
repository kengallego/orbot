// Runs src/main.c outside the console: real network, audio on another thread and PBM captures. See tests/bench.sh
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

static uint8_t screen[240 * LCD_ROWSIZE];
static char caption[40000];
static AudioSourceFunction* speaker;
static PDCallbackFunction* loop;
static int cut, fd = -1;
static SSL* ssl;
static char target_host[64];
static int target_port, target_tls;
static TCPOpenCallback* open_callback;
static TCPConnectionCallback* close_callback;
static FILE* sound_file;

static unsigned millis(void) {
	static time_t s0;
	struct timespec t;
	clock_gettime(CLOCK_MONOTONIC, &t);
	if (!s0) s0 = t.tv_sec - 1;
	return (unsigned)((t.tv_sec - s0) * 1000 + t.tv_nsec / 1000000);
}

// Screen: polygons, patterns and the app's real font (glyphs.h is created by bench.sh).
#include "glyphs.h"
static void pixel(int x, int y, int c) {
	if (x < 0 || y < 0 || x > 399 || y > 239) return;
	uint8_t* b = &screen[y * LCD_ROWSIZE + x / 8];
	int m = 0x80 >> (x & 7);
	if (c) *b |= m; else *b &= ~m;
}
static void g_clear(LCDColor c) { memset(screen, c == kColorWhite ? 255 : 0, sizeof screen); caption[0] = 0; }
static void g_poly(int n, int* p, LCDColor c, LCDPolygonFillRule r) {
	for (int y = 0; y < 240; y++) for (int x = 0; x < 400; x++) {
		int d = 0;
		for (int i = 0, j = n - 1; i < n; j = i++)
			if ((p[i*2+1] > y) != (p[j*2+1] > y) && x < (float)(p[j*2] - p[i*2]) * (y - p[i*2+1]) / (p[j*2+1] - p[i*2+1]) + p[i*2]) d = !d;
		if (d) pixel(x, y, c <= 3 ? c == kColorWhite : (((uint8_t*)c)[y & 7] >> (7 - (x & 7))) & 1);
	}
}
static void g_rect(int x, int y, int w, int h, LCDColor c) { for (int j = y; j < y + h; j++) for (int i = x; i < x + w; i++) pixel(i, j, c == kColorWhite); }
static void g_ring(int x, int y, int w, int h, int l, float a, float b, LCDColor c) {
	float r = w / 2.0f, cx = x + r, cy = y + r;
	for (int j = y; j < y + h; j++) for (int i = x; i < x + w; i++) { float d = hypotf(i + .5f - cx, j + .5f - cy); if (d <= r && d > r - l) pixel(i, j, c == kColorWhite); }
}
static int current_font; // the font in use: position in fonts
static LCDFont* g_font(const char* p, const char** e) { return (LCDFont*)(size_t)(strstr(p, "24") ? 2 : strstr(p, "10") ? 3 : 1); }
static void g_setf(LCDFont* f) { current_font = (int)(size_t)f - 1; }
static const Glyph* glyph(int f, const char** t, const char* end) { // next UTF-8 character
	uint8_t c = *(*t)++;
	int u = c < 0x80 ? c : c < 0xe0 ? c & 31 : c & 15;
	while (*t < end && (**t & 0xc0) == 0x80) u = u << 6 | (*(*t)++ & 63);
	int a = 0, b = fonts[f].n;
	while (a < b) { int m = (a + b) / 2; if (fonts[f].g[m].u < u) a = m + 1; else b = m; }
	if (a < fonts[f].n && fonts[f].g[a].u == u) return &fonts[f].g[a];
	printf("missing glyph: U+%04X\n", u);
	return fonts[f].g;
}
static int g_width(LCDFont* l, const void* v, size_t n, PDStringEncoding e, int k) {
	int w = 0, f = (int)(size_t)l - 1;
	for (const char *t = v, *end = t + n; t < end; ) w += glyph(f, &t, end)->width + fonts[f].sep;
	return w;
}
static LCDBitmapDrawMode draw_mode;
static int g_text(const void* v, size_t n, PDStringEncoding e, int x, int y) {
	strncat(caption, v, n); strcat(caption, " | ");
	for (const char *t = v, *end = t + n; t < end; ) {
		const Glyph* g = glyph(current_font, &t, end);
		int w = fonts[current_font].w, h = fonts[current_font].h;
		for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) if (g->rows[j] >> (w - 1 - i) & 1) pixel(x + i, y + j, draw_mode == kDrawModeFillWhite);
		x += g->width + fonts[current_font].sep;
	}
	return 0;
}
static int in_rounded(int i, int j, int w, int h, int r) {
	int dx = i < r ? r - i : i >= w - r ? i - (w - r - 1) : 0, dy = j < r ? r - j : j >= h - r ? j - (h - r - 1) : 0;
	return i >= 0 && j >= 0 && i < w && j < h && dx * dx + dy * dy <= r * r;
}
static void g_round(int x, int y, int w, int h, int r, LCDColor c) { for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) if (in_rounded(i, j, w, h, r)) pixel(x + i, y + j, c == kColorWhite); }
static void g_outline(int x, int y, int w, int h, int r, int l, LCDColor c) { for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) if (in_rounded(i, j, w, h, r) && !in_rounded(i - l, j - l, w - 2 * l, h - 2 * l, r - l)) pixel(x + i, y + j, c == kColorWhite); }
static void g_ellipse(int x, int y, int w, int h, float a, float b, LCDColor c) {
	float r = w / 2.0f;
	for (int j = 0; j < h; j++) for (int i = 0; i < w; i++) if (hypotf(i + .5f - r, j + .5f - r) <= r) pixel(x + i, y + j, c == kColorWhite);
}
static LCDBitmap* g_bitmap(const char* p, const char** e) { return (LCDBitmap*)(strstr(p, "bubble") ? &crank[0] : &crank[1]); }
static LCDBitmapTable* g_table(const char* p, const char** e) { return (LCDBitmapTable*)1; }
static LCDBitmap* g_cell(LCDBitmapTable* t, int i) { return (LCDBitmap*)&crank[2 + i]; }
static void g_blit(LCDBitmap* b, int x, int y, LCDBitmapFlip f) {
	const Picture* d = (const Picture*)b;
	for (int j = 0; j < d->h; j++) for (int i = 0; i < d->w; i++) { char c = d->p[j * d->w + i]; if (c != ' ') pixel(x + i, y + j, c == '.'); }
}
static LCDBitmapDrawMode g_mode(LCDBitmapDrawMode m) { LCDBitmapDrawMode a = draw_mode; draw_mode = m; return a; }
static uint8_t* g_frame(void) { return screen; }

// Network: real non-blocking sockets and partial writes, as on the console.
static enum accessReply t_acc(const char* s, int p, bool l, const char* m, AccessRequestCallback* cb, void* u) { cb(true, u); return kAccessAsk; }
static TCPConnection* t_new(const char* s, int p, bool l) { cut = 0; snprintf(target_host, sizeof target_host, "%s", s); target_port = p; target_tls = l; fd = socket(AF_INET, SOCK_STREAM, 0); return (TCPConnection*)1; }
static void t_rel(TCPConnection* c) {}
static void t_int(TCPConnection* c, int n) {}
static void t_on_close(TCPConnection* c, TCPConnectionCallback* f) { close_callback = f; }
static PDNetErr t_open(TCPConnection* c, TCPOpenCallback* f, void* u) { open_callback = f; return NET_OK; }
static PDNetErr t_close(TCPConnection* c) { if (ssl) SSL_free(ssl); ssl = NULL; if (fd >= 0) close(fd); fd = -1; return NET_OK; }
static size_t t_available(TCPConnection* c) { int n = 0; char b; if (ssl) { SSL_peek(ssl, &b, 1); return SSL_pending(ssl); } ioctl(fd, FIONREAD, &n); return n; }
static PDNetErr t_err(TCPConnection* c) { return NET_OK; }
static int t_read(TCPConnection* c, void* b, size_t n) { return ssl ? SSL_read(ssl, b, (int)n) : (int)read(fd, b, n); }
static int t_write(TCPConnection* c, const void* b, size_t n) {
	if (n > 700) n = 700;
	if (ssl) { int r = SSL_write(ssl, b, (int)n); return r > 0 ? r : SSL_get_error(ssl, r) == SSL_ERROR_WANT_WRITE ? NET_WRITE_BUSY : NET_WRITE_ERROR; }
	int r = (int)write(fd, b, n);
	return r < 0 ? (errno == EAGAIN ? NET_WRITE_BUSY : NET_WRITE_ERROR) : r;
}
static void fake_network(void) {
	if (open_callback) {
		TCPOpenCallback* f = open_callback;
		open_callback = NULL;
		char p[8];
		snprintf(p, sizeof p, "%d", target_port);
		struct addrinfo hints = { .ai_family = AF_INET, .ai_socktype = SOCK_STREAM }, *dir = NULL;
		int r = getaddrinfo(target_host, p, &hints, &dir);
		if (!r) { r = connect(fd, dir->ai_addr, dir->ai_addrlen); freeaddrinfo(dir); }
		if (!r && target_tls) {
			SSL_CTX* x = SSL_CTX_new(TLS_client_method());
			SSL_CTX_set_default_verify_paths(x);
			SSL_CTX_set_verify(x, SSL_VERIFY_PEER, NULL);
			SSL_CTX_set_mode(x, SSL_MODE_ENABLE_PARTIAL_WRITE | SSL_MODE_ACCEPT_MOVING_WRITE_BUFFER);
			ssl = SSL_new(x);
			SSL_CTX_free(x);
			SSL_set_fd(ssl, fd);
			SSL_set_tlsext_host_name(ssl, target_host);
			SSL_set1_host(ssl, target_host);
			r = SSL_connect(ssl) != 1;
		}
		fcntl(fd, F_SETFL, O_NONBLOCK);
		f((TCPConnection*)1, r ? NET_READ_ERROR : NET_OK, NULL);
	} else if (fd >= 0 && !cut && (net == NETWORK_HANDSHAKE || net == NETWORK_OPEN)) {
		char b;
		if (recv(fd, &b, 1, MSG_PEEK) == 0) { cut = 1; close_callback((TCPConnection*)1, NET_CONNECTION_CLOSED); }
	}
}
static WifiStatus n_status(void) { return kWifiConnected; }

static SDFile* f_open(const char* p, FileOptions m) { char b[300]; snprintf(b, sizeof b, ORBOT_DEMO "/%s", p); return (SDFile*)fopen(b, m & kFileWrite ? "wb" : "rb"); }
static int f_read(SDFile* f, void* b, unsigned n) { return (int)fread(b, 1, n, (FILE*)f); }
static int f_write(SDFile* f, const void* b, unsigned n) { return (int)fwrite(b, 1, n, (FILE*)f); }
static int f_close(SDFile* f) { return fclose((FILE*)f); }
static void s_upd(PDCallbackFunction* f, void* u) { loop = f; }
static void s_buttons(PDButtons* a, PDButtons* b, PDButtons* c) { *a = *b = *c = 0; }
static float s_crank(void) { return 0; }
static unsigned s_epoch(unsigned* ms) { if (ms) *ms = 0; return (unsigned)time(NULL); }
static void s_perif(PDPeripherals p) {}
static void s_accel(float* x, float* y, float* z) { *x = arc4random() / 1e9f; *y = arc4random() / 1e9f; *z = 1; }
static float s_elapsed(void) { return millis() / 1000.0f; }
static int f_rename(const char* a, const char* b) { char x[300], y[300]; snprintf(x, sizeof x, ORBOT_DEMO "/%s", a); snprintf(y, sizeof y, ORBOT_DEMO "/%s", b); return rename(x, y); }
static int f_unlink(const char* p, int r) { char b[300]; snprintf(b, sizeof b, ORBOT_DEMO "/%s", p); return unlink(b); }
static void s_lock(int n) {}
static PDMenuItem* s_menu(const char* t, PDMenuItemCallbackFunction* f, void* u) { printf("menu: %s\n", t); return NULL; }
static PDMenuItem* s_check(const char* t, int v, PDMenuItemCallbackFunction* f, void* u) { printf("menu: %s\n", t); return NULL; }
static int s_value(PDMenuItem* m) { return !text_mode; }
static void s_title(PDMenuItem* m, const char* t) { printf("menu: %s\n", t); }
static void d_rate(float r) {}
static SoundSource* a_add(AudioSourceFunction* f, void* c, int e) { speaker = f; return NULL; }
static int a_mic(RecordCallback* f, void* c, enum MicSource s) { return 1; }

static AccessRequestCallback* pending_mic;
static enum accessReply a_permission(const char* m, AccessRequestCallback* f, void* u) { pending_mic = f; printf("asks for microphone: %s\n", m); return kAccessAsk; }

static void* audio_thread(void* u) { // 256 samples every 5.8 ms, like the console
	int16_t i[256], d[256];
	struct timespec t, n;
	clock_gettime(CLOCK_MONOTONIC, &t);
	for (;;) {
		if (speaker(NULL, i, d, 256)) fwrite(i, 2, 256, sound_file);
		t.tv_nsec += 5804988;
		if (t.tv_nsec >= 1000000000) { t.tv_nsec -= 1000000000; t.tv_sec++; }
		clock_gettime(CLOCK_MONOTONIC, &n);
		long us = (t.tv_sec - n.tv_sec) * 1000000 + (t.tv_nsec - n.tv_nsec) / 1000;
		if (us > 0) usleep((unsigned)us);
	}
}

int main(void) {
	struct playdate_graphics g = { .clear = g_clear, .fillPolygon = g_poly, .fillRect = g_rect, .drawEllipse = g_ring, .loadFont = g_font, .setFont = g_setf, .getTextWidth = g_width, .drawText = g_text, .fillEllipse = g_ellipse, .loadBitmap = g_bitmap, .loadBitmapTable = g_table, .getTableBitmap = g_cell, .drawBitmap = g_blit, .fillRoundRect = g_round, .drawRoundRect = g_outline, .setDrawMode = g_mode, .getDisplayFrame = g_frame };
	struct playdate_tcp t = { .requestAccess = t_acc, .newConnection = t_new, .release = t_rel, .setConnectTimeout = t_int, .setReadTimeout = t_int, .setReadBufferSize = t_int, .setConnectionClosedCallback = t_on_close, .open = t_open, .close = t_close, .getError = t_err, .getBytesAvailable = t_available, .read = t_read, .write = t_write };
	struct playdate_network n = { .tcp = &t, .getStatus = n_status };
	struct playdate_file f = { .open = f_open, .read = f_read, .write = f_write, .close = f_close, .unlink = f_unlink, .rename = f_rename };
	struct playdate_sys s = { .setUpdateCallback = s_upd, .getButtonState = s_buttons, .getCrankChange = s_crank, .setAutoLockDisabled = s_lock, .addMenuItem = s_menu, .addCheckmarkMenuItem = s_check, .setMenuItemTitle = s_title, .getMenuItemValue = s_value, .getCurrentTimeMilliseconds = millis, .getSecondsSinceEpoch = s_epoch, .setPeripheralsEnabled = s_perif, .getAccelerometer = s_accel, .getElapsedTime = s_elapsed };
	struct playdate_display d = { .setRefreshRate = d_rate };
	struct playdate_sound a = { .addSource = a_add, .setMicCallback = a_mic, .requestMicAccess = a_permission };
	PlaydateAPI api = { .system = &s, .file = &f, .graphics = &g, .display = &d, .sound = &a, .network = &n };
	sound_file = fopen(ORBOT_DEMO "/answer.pcm", "wb");
	eventHandler(&api, kEventInit, 0);
	pthread_t h;
	pthread_create(&h, NULL, audio_thread, NULL);
	const char* names[] = { "CONNECTING", "PAIRING", "READY", "LISTENING", "THINKING", "SPEAKING" };
	static char previous[40000];
	int end = 0;
	while (millis() < (getenv("ORBOT_IDLE") ? 150000 : 180000) && !end) {
		unsigned t0 = millis();
		fake_network();
		if (pending_mic) { AccessRequestCallback* f = pending_mic; pending_mic = NULL; f(!getenv("ORBOT_NO_MIC"), NULL); }
		caption[0] = 0;
		loop(NULL);
		if (caption[0] && strcmp(previous, caption)) {
			strcpy(previous, caption);
			printf("%6u ms  %-10s %s\n", t0, choosing ? "LANGUAGES" : history ? "HISTORY" : showing_text() ? "TEXT" : names[state], caption);
			fflush(stdout);
		}
		if (demo_end) end = 1;
		int spare = 33 - (int)(millis() - t0);
		if (spare > 0) usleep(spare * 1000);
	}
	fflush(sound_file);
	return !end;
}
