// Orbot: hold A, talk and listen to Claude or Codex. The computer does the work; see computer/src/protocol.rs.
#include <math.h>
#include <stdlib.h>
#include <string.h>
#include "pd_api.h"
#include "monocypher.h"

static PlaydateAPI* pd;

// Screen and voice language. To add another: here, one more text in each T() and computer/src/language.rs.
enum { ENGLISH, SPANISH, JAPANESE, LANGUAGES };
static const struct { const char *code, *name; } languages[LANGUAGES] = { { "en", "English" }, { "es", "Español" }, { "ja", "日本語" } };
static int language = ENGLISH;
static const char* T(const char* es, const char* en, const char* ja) { return language == JAPANESE ? ja : language == SPANISH ? es : en; }

// ---------- Audio queues (one thread writes and another reads) ----------

typedef struct { uint8_t* data; uint32_t size; volatile uint32_t in, out; } Queue; // size: power of 2
#define BARRIER() __sync_synchronize()
static uint32_t queue_used(Queue* c) { return c->in - c->out; }
static uint32_t queue_free(Queue* c) { return c->size - queue_used(c); }
static void queue_put(Queue* c, uint8_t b) { c->data[c->in & (c->size - 1)] = b; BARRIER(); c->in++; }
static uint8_t queue_get(Queue* c) { uint8_t b = c->data[c->out & (c->size - 1)]; BARRIER(); c->out++; return b; }

static uint8_t mic_mem[1 << 16], voice_mem[1 << 20]; // ~4.5 s of upload and ~47 s of answer
static Queue mic = { mic_mem, sizeof mic_mem, 0, 0 }, voice = { voice_mem, sizeof voice_mem, 0, 0 };

static uint8_t to_mulaw(int s) {
	int sign = s < 0 ? 0x80 : 0, e = 7;
	if (s < 0) s = -s;
	if (s > 32635) s = 32635;
	s += 132;
	for (int m = 0x4000; e > 0 && !(s & m); m >>= 1) e--;
	return ~(sign | (e << 4) | ((s >> (e + 3)) & 0x0f));
}
static int from_mulaw(uint8_t u) {
	u = ~u;
	int v = ((((u & 0x0f) << 3) + 132) << ((u >> 4) & 7)) - 132;
	return u & 0x80 ? -v : v;
}

static volatile float mic_level, voice_level;
static volatile int recording, playing, voice_ended, flush;

static int on_mic(void* ctx, int16_t* d, int n) { // 44100 → 14700 Hz
	static int sum, phase;
	if (!recording) return 1;
	int total = 0;
	for (int i = 0; i < n; i++) {
		total += abs(d[i]);
		sum += d[i];
		if (++phase == 3) { if (queue_free(&mic)) queue_put(&mic, to_mulaw(sum / 3)); sum = phase = 0; }
	}
	if (n) mic_level = total / (n * 32768.0f);
	return 1;
}

static int on_speaker(void* ctx, int16_t* left, int16_t* right, int n) { // 22050 → 44100 Hz
	static int prev;
	if (flush) { voice.out = voice.in; playing = prev = 0; flush = 0; }
	if (!playing) {
		uint32_t available = queue_used(&voice);
		if (available >= 5500 || (voice_ended && available)) playing = 1;
		else { voice_level = 0; return 0; }
	}
	int total = 0;
	for (int i = 0; i < n; i += 2) {
		int m = 0;
		if (queue_used(&voice)) m = from_mulaw(queue_get(&voice)); else playing = 0;
		left[i] = (prev + m) / 2;
		if (i + 1 < n) left[i + 1] = m;
		prev = m;
		total += abs(m);
	}
	if (n) voice_level = total * 2 / (n * 32768.0f);
	return 1;
}

// ---------- State ----------

typedef enum { CONNECTING, PAIRING, READY, LISTENING, THINKING, SPEAKING } State;
static State state = CONNECTING;
static char notice[128] = "", code[16] = "", token[40] = "", server[64] = "", room[33] = ""; // room: the one of the paired computer
static int port = 80, ignoring = 0, since = 0;

static int now(void) { return (int)pd->system->getCurrentTimeMilliseconds(); }
static void set_state(State e) { state = e; since = now(); }
static void notify_n(const char* t, int n) {
	if (n > (int)sizeof notice - 1) for (n = sizeof notice - 1; n && (t[n] & 0xc0) == 0x80; n--); // without splitting a character
	memcpy(notice, t, n);
	notice[n] = 0;
}
static void notify(const char* t) { notify_n(t, (int)strlen(t)); }

// ---------- Chat: text split into lines as it arrives, to measure and draw only what is needed ----------

enum { YOU, AI };
#define TEXT_WIDTH 286
#define LINE_HEIGHT 22
#define MARGIN 6     // between the bubble's edge and its text
#define GAP 8 // between bubbles
#define VIEW_HEIGHT 210
typedef struct { uint16_t start; uint8_t n; uint16_t width; int y; } Line;
typedef struct { uint16_t line, width; uint8_t who; } Message; // line: the first one
static char chat[24000];
static Line lines[1200];
static Message messages[200];
static int chat_n, lines_n, messages_n, height, dirty = 1, new_turn = 1;
static int follow = 1; // at the very bottom: the view follows the new text
static float scroll;
static LCDFont *font, *font_large, *font_small;

static int measure(const char* t, int n) { return pd->graphics->getTextWidth(font, t, n, kUTF8Encoding, 0); }
static void clear_chat(void) { chat_n = lines_n = messages_n = height = 0; scroll = 0; follow = dirty = new_turn = 1; }

static void drop_oldest(void) { // the oldest half, in whole messages
	int k = 1;
	while (k < messages_n - 1 && lines[messages[k].line].start < chat_n / 2 && messages[k].line < lines_n / 2) k++;
	if (messages_n < 2) { clear_chat(); return; }
	int l = messages[k].line, c = lines[l].start, y = lines[l].y - MARGIN;
	memmove(chat, chat + c, chat_n - c);
	memmove(lines, lines + l, (lines_n - l) * sizeof *lines);
	memmove(messages, messages + k, (messages_n - k) * sizeof *messages);
	chat_n -= c; lines_n -= l; messages_n -= k; height -= y; scroll -= y;
	for (int i = 0; i < lines_n; i++) { lines[i].start -= c; lines[i].y -= y; }
	for (int i = 0; i < messages_n; i++) messages[i].line -= l;
}

static int char_at(int i) { // Unicode code of the character starting at i
	const uint8_t* c = (const uint8_t*)chat + i;
	return i + 2 < chat_n && *c >= 0xe0 && *c < 0xf0 ? (c[0] & 15) << 12 | (c[1] & 63) << 6 | (c[2] & 63) : *c;
}
static int cannot_start(int u) { // Japanese marks that can't start a line
	static const uint16_t signs[] = { 0x3001, 0x3002, 0xff0c, 0xff0e, 0x30fb, 0xff1a, 0xff1b, 0xff1f, 0xff01, 0x30fc, 0x3005, 0x300d, 0x300f, 0x3011, 0x3015, 0x3009, 0x300b, 0xff09, 0xff3d, 0xff5d, 0xff5e, 0x301c,
		0x3041, 0x3043, 0x3045, 0x3047, 0x3049, 0x3063, 0x3083, 0x3085, 0x3087, 0x30a1, 0x30a3, 0x30a5, 0x30a7, 0x30a9, 0x30c3, 0x30e3, 0x30e5, 0x30e7 };
	for (int i = 0; i < (int)(sizeof signs / sizeof *signs); i++) if (signs[i] == u) return 1;
	return 0;
}
static int opens(int u) { return u == 0x300c || u == 0x300e || u == 0x3010 || u == 0xff08; }

static int chunk_end(int q) { // where the unbreakable part ends: a word or, in Japanese, a character
	while (q < chat_n && chat[q] == ' ') q++;
	if (char_at(q) < 0x2e80) while (q < chat_n && chat[q] != ' ' && chat[q] != '\n' && char_at(q) < 0x2e80) q++;
	else { while (opens(char_at(q))) q += 3; if (char_at(q) >= 0x2e80) q += 3; }
	while (q < chat_n && cannot_start(char_at(q))) q += 3;
	return q < chat_n ? q : chat_n;
}

static void wrap(void) { // redoes the last line and as many as needed after it
	Message* m = &messages[messages_n - 1];
	for (int p = lines[lines_n - 1].start;;) {
		Line* l = &lines[lines_n - 1];
		int end = p, width = 0;
		while (end < chat_n && chat[end] != '\n') {
			int q = chunk_end(end);
			int a = q - p < 250 ? measure(chat + p, q - p) : 9999;
			if (a > TEXT_WIDTH) {
				if (end > p) break;
				for (q = p, width = 0; q < chat_n; ) { // word longer than the line
					int k = q + 1;
					while (k < chat_n && (chat[k] & 0xc0) == 0x80) k++;
					a = measure(chat + p, k - p);
					if (a > TEXT_WIDTH) break;
					q = k; width = a;
				}
				end = q;
				break;
			}
			end = q; width = a;
		}
		l->start = p; l->n = end - p; l->width = width;
		if (width > m->width) m->width = width;
		if (end >= chat_n) break;
		if (chat[end] == '\n') end++;
		else while (end < chat_n && chat[end] == ' ') end++;
		if (lines_n == (int)(sizeof lines / sizeof *lines)) { chat_n = l->start + l->n; break; }
		lines[lines_n] = (Line) { end, 0, 0, l->y + LINE_HEIGHT };
		lines_n++;
		p = end;
	}
	height = lines[lines_n - 1].y + LINE_HEIGHT + MARGIN;
}

static void add_text(int who, const char* t, int n) {
	int fresh = !messages_n || messages[messages_n - 1].who != who || (who == YOU && new_turn);
	if (who == YOU) new_turn = 0;
	if (fresh) while (n && (*t == '\n' || *t == ' ')) { t++; n--; }
	if (!n) return;
	if (chat_n + n >= (int)sizeof chat || lines_n + n / 8 + 40 > (int)(sizeof lines / sizeof *lines) || messages_n == (int)(sizeof messages / sizeof *messages)) {
		drop_oldest();
		if (!messages_n) fresh = 1;
	}
	if (fresh) {
		messages[messages_n++] = (Message) { lines_n, 0, who };
		lines[lines_n++] = (Line) { chat_n, 0, 0, (height ? height + GAP : 0) + MARGIN };
	}
	memcpy(chat + chat_n, t, n);
	chat_n += n;
	wrap();
	dirty = 1;
}

// ---------- History; see computer/src/history.rs ----------

typedef struct { char engine, id[40], when[12], folder[28], title[76]; } Saved;
static Saved saved[30];
static char engines[4] = ""; // 'c' Claude, 'x' Codex
static char engine = 'c';
static int saved_n, loading, history, selected, confirming;
static const char* name(char m) { return m == 'x' ? "Codex" : "Claude"; }

static void add_entry(const char* d, int n) {
	if (n < 2 || saved_n == (int)(sizeof saved / sizeof *saved)) return;
	Saved* g = &saved[saved_n];
	struct { char* to; int max; } fields[] = { { g->id, sizeof g->id }, { g->when, sizeof g->when }, { g->folder, sizeof g->folder }, { g->title, sizeof g->title } };
	g->engine = d[0];
	int p = 1;
	for (int i = 0; i < 4; i++) {
		int k = 0;
		while (p + k < n && d[p + k]) k++;
		if (p + k >= n || k >= fields[i].max) return; // doesn't fit or isn't complete
		memcpy(fields[i].to, d + p, k + 1);
		p += k + 1;
	}
	saved_n++;
	dirty = 1;
}

// ---------- Network: WebSocket with our own encryption; see computer/src/cipher.rs ----------

static TCPConnection* conn;
static enum { NETWORK_PERMISSION, NETWORK_ASKING, NETWORK_IDLE, NETWORK_OPENING, NETWORK_HANDSHAKE, NETWORK_OPEN, NETWORK_BROKEN, NETWORK_PAUSED, NETWORK_DENIED, NETWORK_DIAG } net = NETWORK_PERMISSION;
static int retry_at;
static uint8_t tx[1 << 16], rx[8192];
static int tx_n, rx_n, last_data, last_ping;
static volatile int closed;
static char reason[64] = ""; // why the last attempt failed
static uint8_t head[14], control[125]; // partially received header and control message
static char greeting[16];
static int head_n, control_n, remaining, greeting_n, greeting_end;
static uint8_t computer_key[32], seed[32], mine[32], my_public[32], up_key[32], down_key[32];
static uint8_t message[4096 + 3 + 16]; // a partially received encrypted message
static int message_n, encrypted;
static uint64_t sent, received;

static void with_number(char* to, const char* t, int number) { // "text" or "text 404"; to: 64 bytes
	char c[12];
	int i = sizeof c - 1, v = abs(number);
	c[i] = 0;
	while (v) { c[--i] = '0' + v % 10; v /= 10; }
	if (number < 0) c[--i] = '-';
	if (number) c[--i] = ' ';
	to[0] = 0;
	strncat(to, t, 48);
	strcat(to, c + i);
}
static void fail(const char* t, int number) { with_number(reason, t, number); net = NETWORK_BROKEN; }

static void frame(int kind, const uint8_t* a, int na, const uint8_t* b, int nb) { // the client always masks
	int n = na + nb;
	if (tx_n + n + 8 > (int)sizeof tx) { fail(T("La conexión va muy lenta", "The connection is too slow", "通信が遅すぎます"), 0); return; }
	tx[tx_n++] = 0x80 | kind;
	if (n < 126) tx[tx_n++] = 0x80 | n;
	else { tx[tx_n++] = 0x80 | 126; tx[tx_n++] = n >> 8; tx[tx_n++] = n & 255; }
	uint8_t* m = tx + tx_n;
	for (int i = 0; i < 4; i++) tx[tx_n++] = rand() >> 4;
	for (int i = 0; i < n; i++) tx[tx_n++] = (i < na ? a[i] : b[i - na]) ^ m[i & 3];
}

static void send_frame(char kind, const void* d, int n) {
	uint8_t b[600], mac[16];
	if (net != NETWORK_OPEN || !encrypted || n + 3 > (int)sizeof b) return;
	b[0] = kind; b[1] = n & 255; b[2] = n >> 8;
	if (n) memcpy(b + 3, d, n);
	uint8_t nonce[24] = { 0 };
	memcpy(nonce, &sent, 8);
	sent++;
	crypto_aead_lock(b, mac, up_key, nonce, NULL, 0, b, n + 3);
	frame(2, b, n + 3, mac, 16);
}

// The console has no random generator: noise from the accelerometer and the clock is accumulated, and the result is
// saved for next time. It doesn't connect until there is enough.
static int noise_n;
static void mix(const void* d, int n) {
	uint8_t t[32 + 64];
	memcpy(t, seed, 32);
	memcpy(t + 32, d, n < 64 ? n : 64);
	crypto_blake2b(seed, 32, t, 32 + (n < 64 ? n : 64));
}
static void gather_noise(void) {
	static int rounds;
	static float previous[3];
	if (noise_n >= 64) return;
	if (!rounds++) pd->system->setPeripheralsEnabled(kAccelerometer);
	struct { float a[3], clock; unsigned s, ms; } m;
	pd->system->getAccelerometer(&m.a[0], &m.a[1], &m.a[2]);
	m.clock = pd->system->getElapsedTime();
	m.s = pd->system->getSecondsSinceEpoch(&m.ms);
	mix(&m, sizeof m);
	if (memcmp(previous, m.a, sizeof previous)) noise_n++;
	memcpy(previous, m.a, sizeof previous);
	if (rounds > 300) noise_n = 64; // 10 s: don't leave the console unusable if the sensor doesn't respond
	if (noise_n >= 64) pd->system->setPeripheralsEnabled(kNone);
}
static void random_bytes(uint8_t* to) {
	struct { unsigned s, ms; float clock; uint32_t audio; } m;
	m.s = pd->system->getSecondsSinceEpoch(&m.ms);
	m.clock = pd->system->getElapsedTime();
	m.audio = mic.in;
	mix(&m, sizeof m);
	uint8_t h[64];
	crypto_blake2b(h, 64, seed, 32);
	memcpy(seed, h, 32);
	memcpy(to, h + 32, 32);
	crypto_wipe(h, 64);
	SDFile* f = pd->file->open("seed.bin", kFileWrite);
	if (f) { pd->file->write(f, seed, 32); pd->file->close(f); }
}

// ---------- Pairing; see computer/src/pairing.rs ----------

static void new_code(void) { // "482 190 735"
	uint8_t a[32];
	random_bytes(a);
	for (int i = 0, j = 0; i < 9; i++) { // 24 bits per digit: negligible bias
		uint32_t v = (uint32_t)a[i * 3] << 16 | a[i * 3 + 1] << 8 | a[i * 3 + 2];
		if (i && i % 3 == 0) code[j++] = ' ';
		code[j++] = '0' + v % 10;
		code[j] = 0;
	}
	crypto_wipe(a, 32);
}
static void digits(char* to) { for (const char* c = code; *c; c++) if (*c != ' ') *to++ = *c; *to = 0; }

static void forget(void) {
	room[0] = token[0] = 0;
	pd->file->unlink("pairing.bin", 0);
}

// "orbot-codigo" and "orbot-pareja" are part of the protocol: the computer uses the same bytes.
static int try_code(const uint8_t* theirs) { // CPace: the same key only if the code is the same
	static const uint8_t zero[32];
	char c[12 + 10] = "orbot-codigo";
	uint8_t h[64], base[32], shared[32];
	digits(c + 12);
	crypto_blake2b(h, 64, (uint8_t*)c, 21);
	crypto_elligator_map(base, h);
	random_bytes(mine);
	crypto_x25519(my_public, mine, base);
	crypto_x25519(shared, mine, theirs);
	crypto_wipe(mine, 32);
	if (!crypto_verify32(shared, zero)) return 0;
	uint8_t t[12 + 96];
	memcpy(t, "orbot-pareja", 12);
	memcpy(t + 12, shared, 32);
	memcpy(t + 44, theirs, 32);
	memcpy(t + 76, my_public, 32);
	crypto_blake2b(h, 64, t, sizeof t);
	memcpy(up_key, h, 32);
	memcpy(down_key, h + 32, 32);
	crypto_wipe(t, sizeof t);
	crypto_wipe(h, 64);
	crypto_wipe(shared, 32);
	sent = received = 0;
	frame(2, my_public, 32, NULL, 0);
	encrypted = 1;
	send_frame('E', NULL, 0);
	return 1;
}

static void save_pairing(const uint8_t* d) { // computer's key, room and token
	memcpy(computer_key, d, 32);
	memcpy(room, d + 32, 32); room[32] = 0;
	memcpy(token, d + 64, 32); token[32] = 0;
	SDFile* f = pd->file->open("pairing.bin", kFileWrite);
	if (f) { pd->file->write(f, d, 96); pd->file->close(f); }
}

static void offer_key(void) {
	random_bytes(mine);
	crypto_x25519_public_key(my_public, mine);
	frame(2, my_public, 32, NULL, 0);
}

static void agree_key(const uint8_t* theirs) {
	uint8_t t[6 + 32 * 5], h[64];
	memcpy(t, "orbot1", 6);
	crypto_x25519(t + 6, mine, computer_key);
	crypto_x25519(t + 38, mine, theirs);
	memcpy(t + 70, my_public, 32);
	memcpy(t + 102, computer_key, 32);
	memcpy(t + 134, theirs, 32);
	crypto_blake2b(h, 64, t, sizeof t);
	memcpy(up_key, h, 32);
	memcpy(down_key, h + 32, 32);
	crypto_wipe(mine, 32);
	crypto_wipe(t, sizeof t);
	crypto_wipe(h, 64);
	sent = received = 0;
	encrypted = 1;
}

static void open_message(void) { // the complete message goes decrypted to rx
	int n = message_n;
	message_n = 0;
	if (!encrypted) {
		if (n != 32) { fail(T("Respuesta no válida", "Invalid answer", "応答が正しくありません"), 0); return; }
		if (!room[0]) { if (!try_code(message)) fail(T("Respuesta no válida", "Invalid answer", "応答が正しくありません"), 0); return; }
		agree_key(message);
		send_frame('H', token, (int)strlen(token));
		return;
	}
	uint8_t nonce[24] = { 0 };
	memcpy(nonce, &received, 8);
	received++;
	n -= 16;
	if (n < 3 || crypto_aead_unlock(rx + rx_n, message + n, down_key, nonce, NULL, 0, message, n)) { fail(room[0] ? T("La clave no coincide", "The key doesn't match", "鍵が一致しません") : T("Ese código no valía", "That code didn't work", "コードが無効でした"), 0); return; }
	rx_n += n;
}

static void request(const char* t) { int n = (int)strlen(t); memcpy(tx + tx_n, t, n); tx_n += n; }
static void greet(void) {
	request("GET ");
	if (room[0]) { request("/c/"); request(room); }
	else { char c[10]; new_code(); digits(c); c[4] = 0; request("/pc/"); request(c); } // the other 5 digits never leave here
	request(" HTTP/1.1\r\nHost: ");
	request(server);
	request("\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\n"
		"Sec-WebSocket-Key: T3Jib3QsIFBsYXlkYXRlIQ==\r\nUser-Agent: Orbot\r\nngrok-skip-browser-warning: 1\r\n\r\n");
}

static enum { MIC_UNASKED, MIC_ASKING, MIC_ALLOWED, MIC_DENIED } mic_permission = MIC_UNASKED;
static void on_mic_permission(bool allowed, void* ud) { mic_permission = allowed ? MIC_ALLOWED : MIC_DENIED; }
static void request_mic(void) { // required since system 3.1
	if (mic_permission != MIC_UNASKED) return;
	mic_permission = MIC_ASKING;
	enum accessReply r = pd->sound->requestMicAccess(T("Orbot te escucha solo mientras mantienes A.", "Orbot only listens while you hold A.", "Orbot only listens while you hold A."), on_mic_permission, NULL);
	if (r != kAccessAsk) mic_permission = r == kAccessAllow ? MIC_ALLOWED : MIC_DENIED;
}

static void stop_mic(void) {
	if (!recording) return;
	recording = 0;
	mic_level = 0;
	pd->sound->setMicCallback(NULL, NULL, kMicInputAutodetect);
}

static void on_close(TCPConnection* c, PDNetErr e) { if (c == conn) closed = 1; }
static void on_open(TCPConnection* c, PDNetErr e, void* ud) {
	if (c != conn) return;
	if (e != NET_OK) { fail(T("Sin conexión: error", "No connection: error", "接続できません: エラー"), e); return; }
	net = NETWORK_HANDSHAKE;
	last_data = now();
	greet();
}
static void on_permission(bool allowed, void* ud) { net = allowed ? NETWORK_IDLE : NETWORK_DENIED; }

static int text_mode;
static char opened[84]; // title of the chat being opened
static void request_history(void) { saved_n = 0; loading = 1; send_frame('L', NULL, 0); }

static void receive(char kind, const char* d, int n) {
	if (kind == 'C') { if (ignoring) ignoring--; return; }
	if (ignoring) return; // leftovers from a cancelled turn
	switch (kind) {
		case 'O':
			reason[0] = 0;
			engines[0] = 0;
			strncat(engines, d, n < 3 ? n : 3);
			if (engines[0]) engine = engines[0];
			send_frame('I', languages[language].code, 2);
			clear_chat(); // if the previous one is resumed, it arrives now
			notify("");
			set_state(READY);
			request_mic();
			if (history) request_history();
			break;
		case 'I': add_entry(d, n); break;
		case 'J': loading = 0; dirty = 1; break;
		case 'B': clear_chat(); if (n) engine = d[0]; break;
		case 'Y': // in text mode you can already see which one it is
			new_turn = 1;
			notify(text_mode ? "" : opened);
			opened[0] = 0;
			since = now();
			break;
		case 'G': // the computer closes on receiving the answer and we come back in, now through its room
			if (n != 96 || room[0]) break;
			send_frame('O', NULL, 0);
			save_pairing((const uint8_t*)d);
			break;
		case 'U': forget(); net = NETWORK_BROKEN; break;
		case 'T': add_text(YOU, d, n); break;
		case 'D': add_text(AI, d, n); if (state == THINKING) since = now(); break;
		case 'W': if (state == THINKING) since = now(); notify_n(d, n); break;
		case 'P': for (int i = 0; i < n; i++) queue_put(&voice, (uint8_t)d[i]); break;
		case 'F': voice_ended = 1; break;
		case 'R': notify_n(d, n); flush = 1; set_state(READY); break;
	}
}

static void read_frames(void) {
	int p = 0;
	while (rx_n - p >= 3) {
		int n = rx[p + 1] | rx[p + 2] << 8;
		if (n + 3 > (int)sizeof rx) { net = NETWORK_BROKEN; return; }
		if (rx_n - p < n + 3) break;
		if (rx[p] == 'P' && !ignoring && (int)queue_free(&voice) < n) break; // the computer waits until there is room
		receive((char)rx[p], (char*)rx + p + 3, n);
		p += n + 3;
	}
	if (p) { memmove(rx, rx + p, rx_n - p); rx_n -= p; }
}

static void unpack(const uint8_t* d, int n) { // network bytes → HTTP greeting, headers and data
	for (int i = 0; i < n && (net == NETWORK_HANDSHAKE || net == NETWORK_OPEN); ) {
		if (net == NETWORK_HANDSHAKE) {
			uint8_t b = d[i++];
			if (greeting_n < 15) greeting[greeting_n++] = b;
			greeting_end = b == "\r\n\r\n"[greeting_end] ? greeting_end + 1 : b == '\r';
			if (greeting_end < 4) continue;
			int http_status = greeting_n > 12 ? atoi(greeting + 9) : 0;
			if (http_status == 101) { net = NETWORK_OPEN; last_ping = now(); if (room[0]) offer_key(); else { reason[0] = 0; set_state(PAIRING); } }
			else if (http_status == 404) fail(T("Abre Orbot en tu ordenador", "Open Orbot on your computer", "PCでOrbotを開いてください"), 0);
			else if (http_status == 409) fail(T("Buscando otro código", "Getting another code", "別のコードを取得中"), 0);
			else if (http_status == 429) fail(T("Demasiados intentos", "Too many attempts", "試行回数が多すぎます"), 0);
			else fail(T("El puente responde", "The bridge answered", "ブリッジの応答:"), http_status);
		} else if (!remaining) {
			head[head_n++] = d[i++];
			if (head_n < 2) continue;
			int length = head[1] & 127, extra = length == 126 ? 2 : 0;
			if (length == 127 || head[1] & 128 || ((head[0] & 8) && length > 125)) { fail(T("Respuesta no válida", "Invalid answer", "応答が正しくありません"), 0); return; }
			if (head_n < 2 + extra) continue;
			remaining = extra ? head[2] << 8 | head[3] : length;
			head_n = control_n = 0;
			if ((head[0] & 15) == 8) { closed = 1; return; } // what was received before is still read
			if (!remaining && (head[0] & 15) == 9) frame(10, NULL, 0, NULL, 0);
			if (!remaining && head[0] & 128 && !(head[0] & 8)) open_message();
		} else {
			int k = remaining < n - i ? remaining : n - i;
			if (head[0] & 8) { memcpy(control + control_n, d + i, k); control_n += k; }
			else if (message_n + k > (int)sizeof message) { fail(T("Respuesta no válida", "Invalid answer", "応答が正しくありません"), 0); return; }
			else { memcpy(message + message_n, d + i, k); message_n += k; }
			i += k;
			remaining -= k;
			if (!remaining && (head[0] & 15) == 9) frame(10, control, control_n, NULL, 0);
			if (!remaining && head[0] & 128 && !(head[0] & 8)) open_message();
		}
	}
}

// ---------- Diagnosis: checks each leg separately ----------

enum { D_PENDING = 1, D_TRYING, D_DENIED, D_TIMEOUT, D_EMPTY }; // 0 is fine; negative, an error from the console
static struct { const char *name, *server; int port, tls, result, ms; } checks[] = {
	{ "play.date", "play.date", 443, 1 },
	{ "Orbot", server, 80, 0 },
};
#define CHECKS ((int)(sizeof checks / sizeof *checks))
static int diag_requested, diag_i, diag_phase, diag_since;
static volatile int diag_permission, diag_result;
static TCPConnection* diag_tcp;

static void diag_on_access(bool allowed, void* ud) { diag_permission = allowed ? 1 : -1; }
static void diag_on_open(TCPConnection* c, PDNetErr e, void* ud) { if (c == diag_tcp && diag_result == D_TRYING) diag_result = e; }
static void diag_start(void) {
	for (int i = 0; i < CHECKS; i++) checks[i].result = D_PENDING;
	diag_requested = diag_i = diag_phase = 0;
	net = NETWORK_DIAG;
}

static void diagnose(void) {
	const struct playdate_tcp* tcp = pd->network->tcp;
	if (diag_i >= CHECKS) return;
	const char* s = checks[diag_i].server;
	int p = checks[diag_i].port, t = checks[diag_i].tls;
	if (diag_phase == 0) {
		const char* purpose = T("Comprobar por qué Orbot no conecta.", "Check why Orbot can't connect.", "Check why Orbot can't connect.");
		checks[diag_i].result = diag_result = D_TRYING;
		diag_permission = 0;
		diag_phase = 1;
		enum accessReply r = tcp->requestAccess(s, p, t, purpose, diag_on_access, NULL);
		if (r != kAccessAsk) diag_permission = r == kAccessAllow ? 1 : -1;
	} else if (diag_phase == 1 && diag_permission) {
		diag_since = now();
		diag_phase = 2;
		if (diag_permission < 0) diag_result = D_DENIED;
		else {
			if (!(diag_tcp = tcp->newConnection(s, p, t))) { diag_result = D_EMPTY; return; }
			tcp->setConnectTimeout(diag_tcp, 15000);
			PDNetErr e = tcp->open(diag_tcp, diag_on_open, NULL);
			if (e != NET_OK) diag_result = e;
		}
	} else if (diag_phase == 2) {
		if (diag_result == D_TRYING && now() - diag_since > 20000) diag_result = D_TIMEOUT;
		if (diag_result == D_TRYING) return;
		checks[diag_i].result = diag_result;
		checks[diag_i].ms = now() - diag_since;
		if (diag_tcp) { TCPConnection* c = diag_tcp; diag_tcp = NULL; tcp->close(c); tcp->release(c); }
		diag_phase = 0;
		diag_i++;
	}
}

static void run_network(void) {
	gather_noise();
	if (net == NETWORK_DIAG) { diagnose(); return; }
	if (diag_requested && net == NETWORK_PAUSED) { diag_start(); return; }
	const struct playdate_tcp* tcp = pd->network->tcp;
	if (net == NETWORK_PERMISSION) {
		net = NETWORK_ASKING;
		enum accessReply r = tcp->requestAccess(server, port, false, T("Orbot habla con la IA de tu ordenador.", "Orbot talks to the AI on your computer.", "Orbot talks to the AI on your computer."), on_permission, NULL);
		if (r == kAccessAllow) net = NETWORK_IDLE;
		if (r == kAccessDeny) net = NETWORK_DENIED;
	} else if (net == NETWORK_IDLE) {
		if (noise_n < 64) return;
		tx_n = rx_n = ignoring = closed = head_n = remaining = greeting_n = greeting_end = message_n = encrypted = 0;
		conn = tcp->newConnection(server, port, false);
		if (!conn) { fail(T("No puedo abrir la red", "Can't open the network", "ネットワークを開けません"), 0); return; }
		net = NETWORK_OPENING;
		last_data = now();
		tcp->setConnectTimeout(conn, 15000);
		tcp->setReadTimeout(conn, 50);
		tcp->setReadBufferSize(conn, 16384);
		tcp->setConnectionClosedCallback(conn, on_close);
		PDNetErr e = tcp->open(conn, on_open, NULL);
		if (e != NET_OK) fail(T("Sin conexión: error", "No connection: error", "接続できません: エラー"), e);
	} else if (net == NETWORK_OPENING) {
		if (closed) fail(T("Sin conexión", "No connection", "接続できません"), tcp->getError(conn));
		else if (now() - last_data > 20000) fail(T("Internet no responde", "The internet isn't responding", "インターネットの応答なし"), 0);
	} else if (net == NETWORK_HANDSHAKE || net == NETWORK_OPEN) {
		static uint8_t raw[sizeof rx];
		int was_closed = closed, got = 0;
		for (int i = 0; i < 8 && (net == NETWORK_HANDSHAKE || net == NETWORK_OPEN); i++) {
			int available = (int)tcp->getBytesAvailable(conn), space = (int)sizeof rx - rx_n - message_n; // what is read always fits in rx once decrypted
			if (available > 0 && space > 0) {
				int n = tcp->read(conn, raw, available < space ? available : space);
				if (n < 0 && n != NET_READ_BUSY && n != NET_READ_TIMEOUT) { fail(T("Conexión cortada: error", "Connection lost: error", "接続が切れました: エラー"), n); return; }
				if (n > 0) { got = 1; last_data = now(); unpack(raw, n); }
			}
			if (net == NETWORK_OPEN) read_frames();
			if (available <= 0 || space <= 0) break;
		}
		if (net != NETWORK_HANDSHAKE && net != NETWORK_OPEN) return;
		if (was_closed && !got) {
			if (state == PAIRING) { // paired, or someone got the code wrong: it changes
				if (!room[0] && encrypted) fail(T("Ese código no valía", "That code didn't work", "コードが無効でした"), 0); else net = NETWORK_BROKEN;
			} else fail(T("Conexión cortada", "Connection lost", "接続が切れました"), 0);
			return;
		}
		if (now() - last_data > (net == NETWORK_HANDSHAKE ? 20000 : 60000)) { fail(T("Internet no responde", "The internet isn't responding", "インターネットの応答なし"), 0); return; }
		if (net == NETWORK_OPEN && now() - last_ping > 20000) { last_ping = now(); frame(9, NULL, 0, NULL, 0); } // the bridge answers
		if (tx_n) {
			int n = tcp->write(conn, tx, tx_n < 4096 ? tx_n : 4096);
			if (n > 0) { memmove(tx, tx + n, tx_n - n); tx_n -= n; }
			else if (n < 0 && n != NET_WRITE_BUSY && n != NET_WRITE_TIMEOUT) fail(T("Conexión cortada: error", "Connection lost: error", "接続が切れました: エラー"), n);
		}
	} else if (net == NETWORK_BROKEN) {
		if (conn) { TCPConnection* c = conn; conn = NULL; tcp->close(c); tcp->release(c); }
		stop_mic();
		flush = 1;
		net = NETWORK_PAUSED;
		retry_at = now() + (state == PAIRING ? 300 : 3000);
		notify("");
		set_state(CONNECTING);
	} else if (net == NETWORK_PAUSED && now() > retry_at) net = NETWORK_IDLE;
}

// ---------- Conversation ----------

static void interrupt(void) {
	if (state != THINKING && state != SPEAKING) return;
	send_frame('X', NULL, 0);
	ignoring++;
	flush = 1;
	notify("");
	set_state(READY);
}

static void send_mic(int all) {
	uint8_t b[512];
	while (queue_used(&mic) >= (all ? 1u : 256u)) {
		int n = 0;
		while (n < (int)sizeof b && queue_used(&mic)) b[n++] = queue_get(&mic);
		send_frame('A', b, n);
	}
}

#ifdef ORBOT_DEMO
#include <stdio.h>
static FILE* demo_voice;
static void demo_mic(void) { // in the simulator, a file acts as the microphone
	for (int i = 0; i < 490 && demo_voice; i++) { int c = fgetc(demo_voice); if (c == EOF) { fclose(demo_voice); demo_voice = NULL; } else { queue_put(&mic, c); mic_level = abs(from_mulaw(c)) / 32768.0f; } }
}
#endif

static void start_talking(void) {
	interrupt();
	if (state != READY) return;
	request_mic();
	if (mic_permission == MIC_ASKING) return;
	if (mic_permission == MIC_DENIED) { notify(T("Permite el micrófono en Ajustes", "Allow the microphone in Settings", "設定でマイクを許可してください")); return; }
	mic.out = mic.in;
	voice_ended = 0;
	notify("");
#ifdef ORBOT_DEMO
	demo_voice = fopen(ORBOT_DEMO "/voice.mulaw", "rb");
	recording = 1;
#else
	if (!pd->sound->setMicCallback(on_mic, NULL, kMicInputAutodetect)) { notify(T("El micrófono no arranca", "The microphone won't start", "マイクを開始できません")); return; }
	recording = 1;
#endif
	send_frame('S', NULL, 0);
	new_turn = follow = 1;
	set_state(LISTENING);
}

static void stop_talking(void) {
	if (state != LISTENING) return;
	stop_mic();
	send_mic(1);
	send_frame('E', NULL, 0);
	set_state(THINKING);
}

static void other_computer(void* ud) {
	if (!room[0]) return;
	forget();
	if (net == NETWORK_HANDSHAKE || net == NETWORK_OPEN) net = NETWORK_BROKEN;
}

static void leave_turn(char kind, const char* d, int n, const char* what) { // the computer answers C and everything before it is ignored
	stop_mic();
	send_frame(kind, (const uint8_t*)d, n);
	ignoring++;
	flush = 1;
	clear_chat();
	notify(what);
	set_state(READY);
}

static int connected(void) { return state != CONNECTING && state != PAIRING; }

static const char* new_chat_title(char m) { // with a single AI there is nothing to choose
	if (strlen(engines) < 2) return T("Chat nuevo", "New chat", "新しい会話");
	return m == 'x' ? T("Chat nuevo con Codex", "New chat with Codex", "Codexと新しい会話") : T("Chat nuevo con Claude", "New chat with Claude", "Claudeと新しい会話");
}
static void chat_with(char m) {
	if (!connected()) return;
	engine = m;
	leave_turn('N', &m, 1, new_chat_title(m));
}
static void drop_mic(void) {
	if (state != LISTENING) return;
	stop_mic();
	send_frame('X', NULL, 0);
	ignoring++;
	set_state(READY);
}
static void open_history(void) {
	history = dirty = 1;
	selected = confirming = 0;
	if (connected()) request_history();
}

static PDMenuItem *menu_text, *menu_languages;
static void save_setting(const char* file, int v) {
	SDFile* f = pd->file->open(file, kFileWrite);
	if (f) { pd->file->write(f, v ? "1" : "0", 1); pd->file->close(f); }
}
static int read_setting(const char* file, int v) {
	char c = 0;
	SDFile* f = pd->file->open(file, kFileReadData);
	if (f) { pd->file->read(f, &c, 1); pd->file->close(f); }
	return c ? c == '1' : v;
}

// The menu is drawn by the system, which doesn't always have Japanese characters
static const char* text_mode_title(void) { return T("Modo texto", "Text mode", "Text mode"); }

static const char* languages_title(void) { return T("Idiomas", "Languages", "Languages"); }
static int choosing, selected_language; // the language screen
static void open_languages(void* ud) {
	if (net == NETWORK_DIAG) return;
	drop_mic();
	history = 0;
	choosing = dirty = 1;
	selected_language = language;
}
static void change_language(int v) {
	choosing = 0;
	if (v == language) return;
	interrupt();
	language = v;
	SDFile* f = pd->file->open("language.txt", kFileWrite);
	if (f) { pd->file->write(f, languages[v].code, 2); pd->file->close(f); }
	pd->system->setMenuItemTitle(menu_text, text_mode_title());
	pd->system->setMenuItemTitle(menu_languages, languages_title());
	reason[0] = 0;
	notify("");
	if (connected()) send_frame('I', languages[v].code, 2); // otherwise, it will be said on connecting
}

static void change_mode(void* ud) {
	text_mode = pd->system->getMenuItemValue(menu_text);
	history = choosing = 0;
	follow = dirty = 1;
	save_setting("mode.txt", text_mode);
}

// Rows: a new chat for each AI, the saved ones and, last, changing computer.
static int new_rows(void) { return connected() ? (int)strlen(engines) : 0; }
static int rows(void) { return new_rows() + (connected() ? saved_n : 0) + 1; }

static void choose(void) {
	int i = selected, n = new_rows();
	if (i == rows() - 1) {
		if (!confirming) { confirming = dirty = 1; return; }
		history = 0;
		clear_chat();
		other_computer(NULL);
		return;
	}
	history = 0;
	if (i < n) { chat_with(engines[i]); return; }
	Saved* g = &saved[i - n];
	char d[41] = { g->engine };
	memcpy(d + 1, g->id, strlen(g->id));
	leave_turn('V', d, 1 + (int)strlen(g->id), T("Abriendo", "Opening", "開いています"));
	strcpy(opened, g->title);
}

static int cranked_rows(float turn, int step) { // one row every 24 degrees
	static float rest;
	rest += turn;
	int k = (int)(rest / 24) + step;
	rest -= (int)(rest / 24) * 24;
	if (k) dirty = 1;
	return k;
}

// ---------- Drawing ----------

#define POINTS 96
#define TURN 6.2831853f
static LCDBitmap *crank_bubble, *crank_text;
static LCDBitmapTable* crank_frames;
static float cosine[POINTS], sine[POINTS];

static void prepare_drawing(void) {
	for (int i = 0; i < POINTS; i++) { float a = i * TURN / POINTS; cosine[i] = cosf(a); sine[i] = sinf(a); }
	const char* err = NULL;
	font = pd->graphics->loadFont("fonts/Orbot", &err); // Roobert with accents; created by font.py
	if (!font) font = pd->graphics->loadFont("/System/Fonts/Roobert-11-Medium.pft", &err);
	font_large = pd->graphics->loadFont("/System/Fonts/Roobert-24-Medium.pft", &err);
	font_small = pd->graphics->loadFont("/System/Fonts/Roobert-10-Bold.pft", &err);
	crank_bubble = pd->graphics->loadBitmap("crank/bubble", &err);
	crank_text = pd->graphics->loadBitmap("crank/text", &err);
	crank_frames = pd->graphics->loadBitmapTable("crank/turn", &err);
}

static void disc(float cx, float cy, float radius, float wobble, float t) { // wobble: how much the edge deforms
	if (wobble < 0.002f) {
		int d = (int)(radius * 2 + 0.5f);
		pd->graphics->fillEllipse((int)(cx - d / 2.0f + 0.5f), (int)(cy - d / 2.0f + 0.5f), d, d, 0, 0, kColorBlack);
		return;
	}
	int p[POINTS * 2];
	for (int i = 0; i < POINTS; i++) {
		float th = i * TURN / POINTS;
		float r = radius * (1 + wobble * (sinf(2 * th + t * 2.3f) + 0.8f * sinf(3 * th - t * 3.1f)));
		p[i * 2] = (int)(cx + cosine[i] * r + 0.5f);
		p[i * 2 + 1] = (int)(cy + sine[i] * r + 0.5f);
	}
	pd->graphics->fillPolygon(POINTS, p, kColorBlack, kPolygonFillNonZero);
}

// When you talk, the ball is a perfect circle beating with your voice; when the AI answers, it beats while deforming.
// While it thinks, it splits into two that spin.
static void ball(float cx, float cy, float t) {
	static float radius = 16, wobble = 0, gap = 0, energy = 0, turn = 0, before = 0;
	float dt = t - before;
	if (dt < 0 || dt > 0.2f) dt = 0.033f;
	before = t;
	float level = state == LISTENING ? mic_level : state == SPEAKING ? voice_level : 0;
	level = sqrtf(level) * 2.2f;
	if (level > 1) level = 1;
	energy += (level - energy) * (level > energy ? 0.55f : 0.18f);

	float r = 46 + 2 * sinf(t * 1.6f), o = 0, h = 0; // at rest, it breathes
	if (state == CONNECTING || state == PAIRING) r = 16 + 4 * sinf(t * 3);
	if (state == LISTENING) r = 44 + 46 * energy;
	if (state == THINKING) { r = 19; h = 27 + 5 * sinf(t * 3); }
	if (state == SPEAKING) { r = 62 + 28 * energy; o = 0.01f + 0.035f * energy; }
	radius += (r - radius) * (state == LISTENING ? 0.5f : 0.3f);
	wobble = state == LISTENING ? 0 : wobble + (o - wobble) * 0.25f;
	gap += (h - gap) * 0.2f;
	turn += dt * 4;

	float x = cosf(turn) * gap, y = sinf(turn) * gap;
	disc(cx + x, cy + y, radius, wobble, t);
	if (gap > 0.5f) disc(cx - x, cy - y, radius, wobble, t);
}

static const char* shorten(const char* t, int width, char* to) { // to: 96 bytes
	int k = (int)strlen(t);
	if (measure(t, k) <= width) return t;
	if (k > 92) k = 92;
	while (k && ((t[k] & 0xc0) == 0x80 || measure(t, k) > width - 16)) k--;
	memcpy(to, t, k);
	strcpy(to + k, "…");
	return to;
}

static void centered(LCDFont* f, const char* t, int y) {
	int n = (int)strlen(t);
	pd->graphics->setFont(f);
	int w = pd->graphics->getTextWidth(f, t, n, kUTF8Encoding, 0);
	pd->graphics->drawText(t, n, kUTF8Encoding, (400 - w) / 2, y);
}

static const char* state_text(void) {
	if (net == NETWORK_DENIED) return T("Permite la red en Ajustes", "Allow the network in Settings", "設定でネットワークを許可してください");
	if (state == CONNECTING) return pd->network->getStatus() == kWifiNotAvailable ? T("Sin WiFi: revisa Ajustes", "No Wi-Fi: check Settings", "Wi-Fiなし: 設定を確認してください") : reason[0] ? reason : T("Conectando", "Connecting", "接続中");
	if (state == LISTENING) return T("Te escucho", "Listening", "聞いています");
	if (state == SPEAKING) return "";
	if (notice[0]) return notice;
	if (state == THINKING) return T("Pensando", "Thinking", "考え中");
	return T("Mantén A para hablar", "Hold A to talk", "Aを押しながら話す");
}

// Bottom left and small: the d-pad, with its left arm filled, opens the history.
static int has_hint(void) { return state == READY && !notice[0]; }
static void draw_hint(int y) {
	pd->graphics->fillRect(12, y, 5, 13, kColorBlack);
	pd->graphics->fillRect(8, y + 4, 13, 5, kColorBlack);
	pd->graphics->fillRect(13, y + 1, 3, 11, kColorWhite);
	pd->graphics->fillRect(13, y + 5, 7, 3, kColorWhite);
	const char* t = T("Historial", "History", "履歴");
	pd->graphics->setFont(language == JAPANESE ? font : font_small);
	pd->graphics->drawText(t, strlen(t), kUTF8Encoding, 25, language == JAPANESE ? y - 4 : y);
	pd->graphics->setFont(font);
}

// Yours, on the right in black; the AI's, on the left in white and with its ball.
static void draw_chat(void) {
	int max = height + 10 - VIEW_HEIGHT;
	if (max < 0) max = 0;
	if (follow && scroll != max) {
		float d = max - scroll;
		scroll = d > VIEW_HEIGHT || d < 2 ? max : scroll + d * 0.4f;
		dirty = 1;
	}
	if (scroll > max) scroll = max;
	if (scroll < 0) scroll = 0;
	static int drawn = -1;
	int b = (int)scroll;
	if (dirty || b != drawn) {
		dirty = 0;
		drawn = b;
		pd->graphics->clear(kColorWhite);
		pd->graphics->setFont(font);
		for (int i = 0; i < messages_n; i++) {
			Message* m = &messages[i];
			int end = i + 1 < messages_n ? messages[i + 1].line : lines_n;
			int y = lines[m->line].y - MARGIN - b + 6, h = (end - m->line) * LINE_HEIGHT + MARGIN * 2 - 2, w = m->width + 20;
			if (y > VIEW_HEIGHT || y + h < 0) continue;
			int x = m->who == YOU ? 386 - w : 30, j = m->line;
			// only the visible part of a very tall bubble is painted
			int y0 = y < -40 ? -40 : y, y1 = y + h > VIEW_HEIGHT + 40 ? VIEW_HEIGHT + 40 : y + h;
			if (m->who == YOU) pd->graphics->fillRoundRect(x, y0, w, y1 - y0, 9, kColorBlack);
			else {
				pd->graphics->drawRoundRect(x, y0, w, y1 - y0, 9, 2, kColorBlack);
				disc(15, y + 17, 7, 0, 0);
			}
			pd->graphics->setDrawMode(m->who == YOU ? kDrawModeFillWhite : kDrawModeFillBlack);
			if (lines[j].y - b < -LINE_HEIGHT) j += (b - LINE_HEIGHT - lines[j].y) / LINE_HEIGHT;
			for (; j < end && lines[j].y - b < VIEW_HEIGHT; j++)
				if (lines[j].n) pd->graphics->drawText(chat + lines[j].start, lines[j].n, kUTF8Encoding, x + 10, lines[j].y - b + 6);
		}
		pd->graphics->setDrawMode(kDrawModeFillBlack);
		if (max) { int h = 200 * VIEW_HEIGHT / (height + 10); if (h < 12) h = 12; pd->graphics->fillRect(393, 5 + (200 - h) * b / max, 3, h, kColorBlack); }
	}
	// Bar: what is happening, always in view
	static float pulse;
	float level = state == LISTENING ? mic_level : state == SPEAKING ? voice_level : 0;
	pulse += (sqrtf(level) * 2 - pulse) * 0.4f;
	float r = state == LISTENING ? 4 + 6 * pulse : state == SPEAKING ? 7 + 4 * pulse : 6;
	if (state == THINKING) r = 5 + 2 * sinf((now() % 1000000) / 160.0f);
	if (r > 11) r = 11;
	pd->graphics->fillRect(0, VIEW_HEIGHT, 400, 240 - VIEW_HEIGHT, kColorWhite);
	pd->graphics->fillRect(0, VIEW_HEIGHT, 400, 1, kColorBlack);
	const char *t = state == SPEAKING ? T("B para callar", "B to stop", "Bで停止") : state_text(), *n = name(engine);
	if (has_hint()) { draw_hint(220); centered(font, t, 215); }
	else {
		char clipped[96];
		t = shorten(t, 280, clipped);
		disc(15, 226, r, 0, 0);
		pd->graphics->setFont(font);
		pd->graphics->drawText(t, strlen(t), kUTF8Encoding, 32, 215);
	}
	if (connected() && strlen(engines) > 1) pd->graphics->drawText(n, strlen(n), kUTF8Encoding, 386 - measure(n, (int)strlen(n)), 215);
}

static void draw_history(void) {
	enum { ROW_HEIGHT = 48, VISIBLE = 5 };
	static int first;
	int total = rows(), n = new_rows();
	if (selected >= total) selected = total - 1;
	if (selected < 0) selected = 0;
	if (selected < first) first = selected;
	if (selected >= first + VISIBLE) first = selected - VISIBLE + 1;
	if (!dirty) return;
	dirty = 0;
	pd->graphics->clear(kColorWhite);
	pd->graphics->setFont(font);
	for (int f = first; f < total && f < first + VISIBLE; f++) {
		char detail[64] = "";
		const char* title;
		int y = (f - first) * ROW_HEIGHT;
		if (f < n) {
			title = new_chat_title(engines[f]);
			if (f == n - 1 && loading) strcat(detail, T("Cargando el historial", "Loading history", "履歴を読み込み中"));
			else if (f == n - 1 && !saved_n) strcat(detail, T("Aún no hay charlas guardadas", "No saved chats yet", "保存された会話はまだありません"));
		} else if (f < total - 1) {
			Saved* g = &saved[f - n];
			title = g->title;
			strcat(detail, name(g->engine));
			strcat(detail, " · "); strcat(detail, g->folder);
			strcat(detail, " · "); strcat(detail, g->when);
		} else {
			title = confirming ? T("¿Seguro? Pulsa A otra vez", "Sure? Press A again", "よろしいですか？もう一度Aを押す") : T("Conectar con otro ordenador", "Connect to another computer", "別のPCに接続");
			strcat(detail, confirming ? T("Se olvidará el de ahora", "The current one will be forgotten", "今の接続は解除されます") : connected() ? "" : T("El de ahora no responde", "The current one isn't responding", "今のPCは応答していません"));
		}
		if (f == selected) pd->graphics->fillRoundRect(4, y + 2, 384, ROW_HEIGHT - 4, 9, kColorBlack);
		pd->graphics->setDrawMode(f == selected ? kDrawModeFillWhite : kDrawModeFillBlack);
		int k = (int)strlen(title), d = (int)strlen(detail);
		char clipped[96];
		title = shorten(title, 364, clipped);
		k = (int)strlen(title);
		pd->graphics->drawText(title, k, kUTF8Encoding, 14, y + (d ? 4 : 14));
		if (d) pd->graphics->drawText(detail, d, kUTF8Encoding, 14, y + 24);
	}
	pd->graphics->setDrawMode(kDrawModeFillBlack);
	if (total > VISIBLE) { int h = 228 * VISIBLE / total; if (h < 12) h = 12; pd->graphics->fillRect(393, 6 + (228 - h) * first / (total - VISIBLE), 3, h, kColorBlack); }
}

static void draw_languages(void) {
	enum { ROW_HEIGHT = 44, TOP = 58, VISIBLE = 4 };
	if (!dirty) return;
	dirty = 0;
	int first = selected_language < VISIBLE ? 0 : selected_language - VISIBLE + 1;
	pd->graphics->clear(kColorWhite);
	pd->graphics->setFont(font_large);
	pd->graphics->drawText(languages_title(), strlen(languages_title()), kUTF8Encoding, 14, 12);
	pd->graphics->setFont(font);
	for (int i = first; i < LANGUAGES && i < first + VISIBLE; i++) {
		int y = TOP + (i - first) * ROW_HEIGHT, n = (int)strlen(languages[i].name);
		if (i == selected_language) pd->graphics->fillRoundRect(4, y, 392, ROW_HEIGHT - 4, 9, kColorBlack);
		pd->graphics->setDrawMode(i == selected_language ? kDrawModeFillWhite : kDrawModeFillBlack);
		pd->graphics->drawText(languages[i].name, n, kUTF8Encoding, 14, y + 9);
		if (i == language) pd->graphics->fillEllipse(372, y + 15, 10, 10, 0, 0, i == selected_language ? kColorWhite : kColorBlack); // the current one
	}
	pd->graphics->setDrawMode(kDrawModeFillBlack);
}

// The official Playdate indicator (CoreLibs/ui/crankIndicator.lua, Lua only), with its same pictures and timing.
// It appears on entering the chat and leaves when the crank turns or after two rounds of the animation.
enum { TEXT_FRAMES = 14, TURN_FRAMES = 12, HINT_FRAMES = TEXT_FRAMES + TURN_FRAMES * 3 };
static int crank_since, crank_alive;

static void draw_crank(void) {
	if (!crank_alive) return;
	int c = (now() - crank_since) / 50;
	dirty = 1; // repaints what is below, also when removing it
	if (c >= HINT_FRAMES * 2) { crank_alive = 0; return; }
	c %= HINT_FRAMES;
	pd->graphics->setDrawMode(kDrawModeCopy);
	if (crank_bubble) pd->graphics->drawBitmap(crank_bubble, 400 - 88, 210 - 26, kBitmapUnflipped);
	LCDBitmap* b = c < TEXT_FRAMES ? crank_text : crank_frames ? pd->graphics->getTableBitmap(crank_frames, (c - TEXT_FRAMES) % TURN_FRAMES) : NULL;
	int w = c < TEXT_FRAMES ? 56 : 52, h = c < TEXT_FRAMES ? 32 : 38;
	if (b) pd->graphics->drawBitmap(b, 400 - 88 + (76 - w) / 2, 210 - 26 + (52 - h) / 2, kBitmapUnflipped);
	pd->graphics->setDrawMode(kDrawModeFillBlack);
}

static int showing_text(void) { return !history && !choosing && net != NETWORK_DIAG && state != PAIRING && messages_n && text_mode; }

static void draw(void) {
	static int prev = -1;
	int view = choosing ? 3 : history ? 2 : showing_text();
	if (view != prev) {
		dirty = 1;
		prev = view;
		crank_alive = view == 1;
		crank_since = now();
	}
	pd->graphics->setDrawMode(kDrawModeFillBlack);
	if (view == 3) { draw_languages(); return; }
	if (view == 2) { draw_history(); return; }
	if (view == 1) { draw_chat(); draw_crank(); return; }
	pd->graphics->clear(kColorWhite);
	if (net == NETWORK_DIAG) {
		WifiStatus w = pd->network->getStatus();
		centered(font, w == kWifiConnected ? T("WiFi conectada", "Wi-Fi connected", "Wi-Fi接続済み") : w == kWifiNotAvailable ? T("WiFi no disponible", "Wi-Fi not available", "Wi-Fiは使えません") : T("WiFi sin conectar", "Wi-Fi not connected", "Wi-Fi未接続"), 8);
		for (int i = 0; i < CHECKS; i++) {
			const char* texts[] = { T("bien", "OK", "OK"), "", T("probando", "testing", "確認中"), T("sin permiso", "not allowed", "許可なし"), T("no responde", "timed out", "時間切れ"), T("sin respuesta", "no answer", "応答なし") };
			char r[64], ms[64];
			int e = checks[i].result, y = 78 + i * 40;
			with_number(r, e < 0 ? "error" : texts[e], e < 0 ? e : 0);
			pd->graphics->drawText(checks[i].name, strlen(checks[i].name), kUTF8Encoding, 16, y);
			pd->graphics->drawText(r, strlen(r), kUTF8Encoding, 218, y);
			if (e == D_PENDING || e == D_TRYING) continue;
			with_number(ms, "", checks[i].ms);
			strcat(ms, " ms");
			pd->graphics->drawText(ms, strlen(ms), kUTF8Encoding, 315, y);
		}
		centered(font, diag_i < CHECKS ? T("Comprobando la red", "Checking the network", "ネットワークを確認中") : T("Listo. B para volver", "Done. B to go back", "完了。Bで戻る"), 212);
		return;
	}
	ball(200, state == PAIRING ? 62 : 104, (now() % 1000000) / 1000.0f);
	const char* footer = state_text();
	if (state == CONNECTING && net != NETWORK_DENIED) { centered(font, footer, 188); footer = diag_requested ? T("Un momento", "One moment", "お待ちください") : T("A para comprobar la red", "A to check the network", "Aでネットワークを確認"); }
	if (state == PAIRING) { centered(font_large, code, 130); footer = T("Escríbelo en Orbot, en tu ordenador", "Type it in Orbot on your computer", "PCのOrbotに入力してください"); }
	char clipped[96];
	centered(font, shorten(footer, 384, clipped), 212);
	if (has_hint()) draw_hint(217);
}

// ---------- Loop ----------

#ifdef ORBOT_DEMO
static float demo_turn;
static int demo_end, demo_free;
static void demo(PDButtons* pressed, PDButtons* released) { // script: h history, b/s down/up, a, v back, g talk, G talk without waiting, n new, i language screen, l left, t text, r/f crank, . wait
	static int step = 0, when = 0, shot = 0, last = -1, i = 0;
	const char* script = getenv("ORBOT_SCRIPT") ? getenv("ORBOT_SCRIPT") : "g";
	if (state == CONNECTING && reason[0] && net != NETWORK_DIAG && getenv("ORBOT_DIAG")) *pressed |= kButtonA;
	demo_turn = 0;
	if (step == 0 && (state == READY || demo_free || getenv("ORBOT_OFFLINE")) && mic_permission != MIC_ASKING && !loading && (!notice[0] || demo_free) && !getenv("ORBOT_IDLE") && now() > when) {
		when = now() + 700;
		switch (script[i]) {
			case 0: step = 9; demo_end = 1; break;
			case 'h': open_history(); i++; break;
			case 'b': *pressed |= kButtonDown; i++; break;
			case 's': *pressed |= kButtonUp; i++; break;
			case 'a': *pressed |= kButtonA; i++; break;
			case 'v': *pressed |= kButtonB; i++; break;
			case 'n': chat_with(engine); i++; break;
			case 'i': open_languages(NULL); i++; break;
			case 'l': *pressed |= kButtonLeft; i++; break;
			case 't': change_mode(NULL); i++; break;
			case 'r': demo_turn = -120; i++; break;
			case 'f': demo_turn = 120; i++; break;
			case 'G': demo_free = 1; // without waiting for the answer
			case 'g': *pressed |= kButtonA; step = 1; i++; break;
			default: i++;
		}
	}
	else if (step == 1 && state == LISTENING && !demo_voice) { *released |= kButtonA; step = demo_free ? 0 : 2; when = now() + 500; }
	else if (step == 2 && now() > when && state == READY) { step = 0; when = now() + 600; }
	int key = choosing ? 7 : history ? 8 : showing_text() ? 9 : (int)state;
	int every = getenv("ORBOT_SHOT_MS") ? atoi(getenv("ORBOT_SHOT_MS")) : 700;
	if (key != last || now() / every != shot) {
		shot = now() / every; last = key;
		char n[256]; snprintf(n, sizeof n, ORBOT_DEMO "/shot-%d-%06d.pbm", key, now() % 1000000);
		FILE* f = fopen(n, "wb"); if (!f) return;
		fprintf(f, "P4\n400 240\n");
		uint8_t* m = pd->graphics->getDisplayFrame();
		for (int y = 0; m && y < 240; y++) for (int x = 0; x < 50; x++) fputc(~m[y * LCD_ROWSIZE + x] & 255, f);
		fclose(f);
	}
}
#endif

static int update(void* ud) {
	PDButtons held, pressed, released;
	pd->system->getButtonState(&held, &pressed, &released);
#ifdef ORBOT_DEMO
	demo(&pressed, &released);
	if (state == LISTENING) demo_mic();
#endif
	run_network();

	if (net == NETWORK_DIAG) {
		if ((pressed & kButtonB) && diag_i >= CHECKS) net = NETWORK_IDLE;
		history = choosing = 0;
		pressed = 0;
	}
	float turn = pd->system->getCrankChange();
#ifdef ORBOT_DEMO
	turn = demo_turn;
#endif
	if (history || choosing) {
		int k = cranked_rows(turn, (pressed & kButtonDown ? 1 : 0) - (pressed & kButtonUp ? 1 : 0));
		if (choosing) {
			selected_language += k;
			if (selected_language < 0) selected_language = 0;
			if (selected_language >= LANGUAGES) selected_language = LANGUAGES - 1;
			if (pressed & kButtonA) change_language(selected_language);
			else if (pressed & (kButtonB | kButtonLeft)) choosing = 0;
			pressed = 0;
		} else if (k) { selected += k; confirming = 0; }
		if (pressed & kButtonA) choose();
		else if (pressed & (kButtonB | kButtonLeft)) history = 0;
		pressed = held = 0;
		turn = 0;
	}
	if ((pressed & kButtonLeft) && net != NETWORK_DIAG && state != LISTENING && state != PAIRING) { open_history(); pressed = 0; }
	if ((pressed & kButtonA) && state == CONNECTING) diag_requested = 1;
	if (pressed & kButtonA) start_talking();
	if (state == LISTENING) {
		send_mic(0);
		if ((released & kButtonA) || now() - since > 85000) stop_talking();
	}
	if (pressed & kButtonB) interrupt();

	int arrow = (held & kButtonDown ? 8 : 0) - (held & kButtonUp ? 8 : 0);
	if (showing_text() && (turn != 0 || arrow)) {
		if (turn != 0) { crank_alive = 0; dirty = 1; }
		scroll += turn * 0.8f + arrow;
		follow = scroll >= height + 10 - VIEW_HEIGHT - 4;
	}

	if (state == READY && notice[0] && now() - since > 4000) notify("");
	if (state == THINKING && playing) set_state(SPEAKING);
	if ((state == THINKING || state == SPEAKING) && voice_ended && !playing && !flush && !queue_used(&voice)) { notify(""); set_state(READY); }
	if (state == THINKING && now() - since > 330000) net = NETWORK_BROKEN;

	static int awake = -1;
	int active = state == LISTENING || state == THINKING || state == SPEAKING || state == PAIRING;
	if (active != awake) pd->system->setAutoLockDisabled(awake = active);

	draw();
	return 1;
}

// Up to 0.9 the files had Spanish names
static void rename_old_files(void) {
	static const char* const names[][2] = { { "semilla.bin", "seed.bin" }, { "pareja.bin", "pairing.bin" }, { "idioma.txt", "language.txt" }, { "modo.txt", "mode.txt" }, { "servidor.txt", "server.txt" } };
	for (int i = 0; i < (int)(sizeof names / sizeof *names); i++) {
		SDFile* f = pd->file->open(names[i][1], kFileReadData);
		if (f) pd->file->close(f); else pd->file->rename(names[i][0], names[i][1]);
	}
}

static void load_settings(void) {
	char b[96];
	uint8_t d[96] = { 0 };
	SDFile* f = pd->file->open("server.txt", kFileRead | kFileReadData); // bridge address; the Data folder wins
	if (f) {
		int n = pd->file->read(f, b, sizeof b - 1);
		pd->file->close(f);
		b[n > 0 ? n : 0] = 0;
		char* colon = strchr(b, ':');
		if (colon) { *colon = 0; port = atoi(colon + 1); }
		b[strcspn(b, "\r\n ")] = 0;
		b[sizeof server - 1] = 0;
		strcpy(server, b);
	}
	text_mode = read_setting("mode.txt", 0);
	language = read_setting("ingles.txt", 1) ? ENGLISH : SPANISH; // the one from 0.8
	f = pd->file->open("language.txt", kFileReadData);
	if (f) {
		int n = pd->file->read(f, b, 2);
		pd->file->close(f);
		for (int i = 0; i < LANGUAGES; i++) if (n == 2 && !memcmp(b, languages[i].code, 2)) language = i;
	}
	f = pd->file->open("seed.bin", kFileReadData);
	if (f) { pd->file->read(f, d, 32); pd->file->close(f); mix(d, 32); }
	f = pd->file->open("pairing.bin", kFileReadData);
	if (f) {
		if (pd->file->read(f, d, 96) == 96) { memcpy(computer_key, d, 32); memcpy(room, d + 32, 32); memcpy(token, d + 64, 32); }
		pd->file->close(f);
	}
}

#ifdef _WINDLL
__declspec(dllexport)
#endif
int eventHandler(PlaydateAPI* playdate, PDSystemEvent event, uint32_t arg) {
	if (event == kEventInit) {
		pd = playdate;
		prepare_drawing();
		rename_old_files();
		load_settings();
		pd->display->setRefreshRate(30);
		pd->sound->addSource(on_speaker, NULL, 0);
		menu_text = pd->system->addCheckmarkMenuItem(text_mode_title(), text_mode, change_mode, NULL);
		menu_languages = pd->system->addMenuItem(languages_title(), open_languages, NULL);
		pd->system->setUpdateCallback(update, NULL);
	} else if (event == kEventLock || event == kEventTerminate) {
		if (state == LISTENING) drop_mic(); else interrupt();
		if (event == kEventTerminate) { stop_mic(); if (conn) { pd->network->tcp->close(conn); conn = NULL; } }
	}
	return 0;
}
