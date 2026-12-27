/* SPDX-License-Identifier: GPL-2.0-or-later
 *
 * OBS source that draws the newest frame the PhoneCam app has shared. The picture stays on the
 * graphics card the whole way, and nothing is queued. */
#define COBJMACROS
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <d3d11.h>
#include <shellapi.h>
#include <stdio.h>
#include <stdlib.h>
#include <obs-module.h>
#include "share.h"

OBS_DECLARE_MODULE()

/* The app updates its sign of life every 200 ms or faster. */
#define DEAD_AFTER_MS 1000

/* The settings shared with the app, whose own are the real ones: OBS keeps a copy that follows them,
 * and sends only what was changed here. So an old scene can't change the camera when OBS starts. */
enum kind { TEXT, FLAG, WHOLE, REAL };
static const struct key {
	const char *name;
	enum kind kind;
} KEYS[] = {
	/* A new camera or size resets some of the others, so these two go first. */
	{"camera", TEXT},     {"size", TEXT},          {"zoom", REAL},   {"brightness", WHOLE}, {"torch", FLAG},
	{"lock_focus", FLAG}, {"lock_exposure", FLAG}, {"aspect", TEXT}, {"mirror", FLAG},      {"turns", TEXT},
};
#define KEY_COUNT (sizeof(KEYS) / sizeof(KEYS[0]))
#define VALUE 40

struct phonecam {
	obs_source_t *source;
	HANDLE mapping, control_mapping;
	struct phonecam_share *share;
	struct phonecam_control *control;
	/* Guards `known` and `choices`: OBS changes settings on more than one thread. */
	SRWLOCK lock;
	char known[KEY_COUNT][VALUE]; /* what the app has, as far as we know */
	uint64_t choices;             /* which phone and modes the settings window shows */
	LONG seen;                    /* `control->turn` at the last look */
	bool was_open;                /* the app, at the last look */
	volatile bool keep;           /* the last picture, when the phone is gone */
	int64_t last;                 /* the frame drawn last, while its textures are open */
	gs_texture_t *textures[PHONECAM_TEXTURES];
	LONG change; /* which set of textures is open */
	uint32_t width, height;
	int64_t ticks_per_ms;
};

static int64_t now(void)
{
	LARGE_INTEGER t;
	QueryPerformanceCounter(&t);
	return t.QuadPart;
}

static const char *get_name(void *unused)
{
	UNUSED_PARAMETER(unused);
	return "PhoneCam Live"; /* some PCs still have an older plugin named PhoneCam */
}

static void close_textures(struct phonecam *p)
{
	for (int i = 0; i < PHONECAM_TEXTURES; i++) {
		gs_texture_destroy(p->textures[i]);
		p->textures[i] = NULL;
	}
	p->change = 0;
	p->last = 0;
	p->width = p->height = 0;
}

static void destroy(void *data)
{
	struct phonecam *p = data;
	obs_enter_graphics();
	close_textures(p);
	obs_leave_graphics();
	if (p->share)
		UnmapViewOfFile(p->share);
	if (p->mapping)
		CloseHandle(p->mapping);
	if (p->control)
		UnmapViewOfFile(p->control);
	if (p->control_mapping)
		CloseHandle(p->control_mapping);
	bfree(p);
}

/* Tells the app which graphics card to decode on. */
static int64_t adapter(void)
{
	int64_t id = 0;
	obs_enter_graphics();
	if (gs_get_device_type() == GS_DEVICE_DIRECT3D_11) {
		ID3D11Device *device = gs_get_device_obj();
		IDXGIDevice *dxgi = NULL;
		IDXGIAdapter *card = NULL;
		DXGI_ADAPTER_DESC desc;
		if (SUCCEEDED(ID3D11Device_QueryInterface(device, &IID_IDXGIDevice, (void **)&dxgi))) {
			if (SUCCEEDED(IDXGIDevice_GetAdapter(dxgi, &card))) {
				if (SUCCEEDED(IDXGIAdapter_GetDesc(card, &desc)))
					id = (int64_t)desc.AdapterLuid.HighPart << 32 | desc.AdapterLuid.LowPart;
				IDXGIAdapter_Release(card);
			}
			IDXGIDevice_Release(dxgi);
		}
	}
	obs_leave_graphics();
	return id;
}

/* Whichever of the app and OBS starts first creates it, filled with zeros. */
static void *share_memory(const wchar_t *name, DWORD size, HANDLE *mapping)
{
	*mapping = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, size, name);
	return *mapping ? MapViewOfFile(*mapping, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, size) : NULL;
}

/* ---- Settings ---- */

static bool app_open(const struct phonecam *p)
{
	return p->share->alive && now() - p->share->alive <= DEAD_AFTER_MS * p->ticks_per_ms;
}

/* What the app says now. False if it isn't open. */
static bool read_app(struct phonecam *p, char text[PHONECAM_TEXT], LONG *done)
{
	struct phonecam_control *c = p->control;
	if (!app_open(p))
		return false;
	for (int i = 0; i < 1000; i++) {
		LONG turn = InterlockedOr(&c->turn, 0);
		if (turn && !(turn & 1)) {
			memcpy(text, c->text, PHONECAM_TEXT);
			text[PHONECAM_TEXT - 1] = 0;
			*done = c->done;
			MemoryBarrier();
			if (c->turn == turn)
				return true;
		}
		YieldProcessor();
	}
	return false;
}

/* Copies the value of the first line with this name. */
static bool find(const char *text, const char *name, char *out, size_t size)
{
	size_t n = strlen(name);
	for (; text; text = strchr(text, '\n'), text = text ? text + 1 : NULL) {
		if (strncmp(text, name, n) || text[n] != '=')
			continue;
		text += n + 1;
		snprintf(out, size, "%.*s", (int)strcspn(text, "\n"), text);
		return true;
	}
	return false;
}

static void get_value(obs_data_t *settings, const struct key *k, char out[VALUE])
{
	switch (k->kind) {
	case TEXT:
		snprintf(out, VALUE, "%s", obs_data_get_string(settings, k->name));
		break;
	case FLAG:
		snprintf(out, VALUE, "%d", obs_data_get_bool(settings, k->name));
		break;
	case WHOLE:
		snprintf(out, VALUE, "%d", (int)obs_data_get_int(settings, k->name));
		break;
	case REAL:
		snprintf(out, VALUE, "%.2f", obs_data_get_double(settings, k->name));
	}
}

static void set_value(obs_data_t *settings, const struct key *k, const char *value)
{
	switch (k->kind) {
	case TEXT:
		obs_data_set_string(settings, k->name, value);
		break;
	case FLAG:
		obs_data_set_bool(settings, k->name, *value == '1');
		break;
	case WHOLE:
		obs_data_set_int(settings, k->name, atoi(value));
		break;
	case REAL:
		obs_data_set_double(settings, k->name, atof(value));
	}
}

/* Asks the app for everything that was changed in OBS. */
static void update(void *data, obs_data_t *settings)
{
	struct phonecam *p = data;
	struct phonecam_control *c = p->control;
	p->keep = obs_data_get_bool(settings, "keep");
	AcquireSRWLockExclusive(&p->lock);
	for (size_t i = 0; i < KEY_COUNT; i++) {
		char value[VALUE];
		get_value(settings, &KEYS[i], value);
		if (!strcmp(value, p->known[i]))
			continue;
		strcpy(p->known[i], value);
		LONG n = InterlockedOr(&c->asks, 0);
		snprintf(c->ask[(uint32_t)n % PHONECAM_ASKS], PHONECAM_LINE, "%s=%s", KEYS[i].name, value);
		InterlockedIncrement(&c->asks);
	}
	ReleaseSRWLockExclusive(&p->lock);
}

/* Takes over what changed in the app. True if the settings window should show something else. */
static bool follow(struct phonecam *p, obs_data_t *settings)
{
	char text[PHONECAM_TEXT], value[VALUE];
	LONG done;
	uint64_t choices = 0;
	bool changed = false;
	bool open = read_app(p, text, &done);
	AcquireSRWLockExclusive(&p->lock);
	/* While an ask is on its way, the app still has the old value. */
	if (open && done == InterlockedOr(&p->control->asks, 0)) {
		for (size_t i = 0; i < KEY_COUNT; i++) {
			if (!find(text, KEYS[i].name, value, VALUE) || !strcmp(value, p->known[i]))
				continue;
			strcpy(p->known[i], value);
			set_value(settings, &KEYS[i], value);
			changed = true;
		}
	}
	if (open) {
		choices = 14695981039346656037ull;
		find(text, "camera", value, VALUE);
		const char *rest = strstr(text, "\nphone=");
		for (const char *s = value; *s; s++)
			choices = (choices ^ (uint8_t)*s) * 1099511628211ull;
		for (const char *s = rest ? rest : ""; *s; s++)
			choices = (choices ^ (uint8_t)*s) * 1099511628211ull;
	}
	changed |= choices != p->choices;
	p->choices = choices;
	ReleaseSRWLockExclusive(&p->lock);
	return changed;
}

/* Runs on OBS's window thread, where the settings may be changed. */
static void follow_later(void *param)
{
	obs_weak_source_t *weak = param;
	obs_source_t *source = obs_weak_source_get_source(weak);
	obs_weak_source_release(weak);
	if (!source)
		return;
	obs_data_t *settings = obs_source_get_settings(source);
	if (follow(obs_obj_get_data(source), settings))
		obs_source_update_properties(source);
	obs_data_release(settings);
	obs_source_release(source);
}

static void get_defaults(obs_data_t *settings)
{
	obs_data_set_default_string(settings, "size", "auto");
	obs_data_set_default_double(settings, "zoom", 1);
	obs_data_set_default_string(settings, "aspect", "full");
	obs_data_set_default_string(settings, "turns", "0");
}

static const wchar_t *app_path(void)
{
	static wchar_t path[MAX_PATH];
	DWORD n = ExpandEnvironmentStringsW(L"%ProgramFiles%\\PhoneCam\\phonecam.exe", path, MAX_PATH);
	return n && n <= MAX_PATH && GetFileAttributesW(path) != INVALID_FILE_ATTRIBUTES ? path : NULL;
}

static bool open_app(obs_properties_t *props, obs_property_t *button, void *data)
{
	UNUSED_PARAMETER(props);
	UNUSED_PARAMETER(button);
	UNUSED_PARAMETER(data);
	if (app_path())
		ShellExecuteW(NULL, L"open", app_path(), NULL, NULL, SW_SHOWNORMAL);
	return false; /* the window changes by itself once the app is there */
}

/* "1280x720@30" as people say it. */
static void readable(const char *mode, char *out, size_t size)
{
	int width, height, fps;
	if (sscanf(mode, "%dx%d@%d", &width, &height, &fps) == 3)
		snprintf(out, size, "%dp at %d fps", height, fps);
	else
		snprintf(out, size, "%s", mode);
}

static obs_property_t *add_list(obs_properties_t *to, const char *name, const char *title)
{
	return obs_properties_add_list(to, name, title, OBS_COMBO_TYPE_LIST, OBS_COMBO_FORMAT_STRING);
}

/* Cuts the next part off, up to `end`. */
static char *part(char **rest, char end)
{
	char *start = *rest, *at = strchr(start, end);
	*rest = at ? at + 1 : start + strlen(start);
	if (at)
		*at = 0;
	return start;
}

/* The controls for the camera in use. Changes `text`. */
static obs_properties_t *camera_controls(char *text)
{
	char chosen[VALUE] = "";
	find(text, "camera", chosen, VALUE);
	obs_properties_t *to = obs_properties_create();
	obs_property_t *cameras = add_list(to, "camera", "Camera");
	obs_property_t *sizes = add_list(to, "size", "Resolution");
	obs_property_list_add_string(sizes, "Fastest for this phone", "auto");
	for (char *line; *text;) {
		line = part(&text, '\n');
		if (strncmp(line, "lens=", 5))
			continue;
		line += 5;
		char *id = part(&line, ';'), *name = part(&line, ';');
		bool torch = *part(&line, ';') == '1';
		double from = atof(part(&line, ';')), to_zoom = atof(part(&line, ';'));
		int dark = atoi(part(&line, ';')), bright = atoi(part(&line, ';'));
		obs_property_list_add_string(cameras, name, id);
		if (strcmp(id, chosen))
			continue;
		while (*line) {
			char title[VALUE], *mode = part(&line, ',');
			readable(mode, title, VALUE);
			obs_property_list_add_string(sizes, title, mode);
		}
		if (from < to_zoom) {
			obs_property_t *zoom = obs_properties_add_float_slider(to, "zoom", "Zoom", from, to_zoom, 0.1);
			obs_property_float_set_suffix(zoom, "x");
			obs_property_set_long_description(zoom, "Zooming to 2x or more can lower the delay.");
		}
		if (dark < bright)
			obs_properties_add_int_slider(to, "brightness", "Brightness", dark, bright, 1);
		obs_properties_add_bool(to, "lock_focus", "Hold the focus");
		obs_properties_add_bool(to, "lock_exposure", "Hold brightness and colour");
		if (torch)
			obs_properties_add_bool(to, "torch", "Phone's light");
	}
	return to;
}

static obs_properties_t *picture_controls(void)
{
	static const char *const shapes[][2] = {
		{"Full picture", "full"},          {"16:9 (YouTube, Twitch, Zoom)", "16:9"},
		{"9:16 (TikTok, Shorts, Reels)", "9:16"}, {"1:1 (square)", "1:1"},
		{"4:5 (Instagram portrait)", "4:5"},      {"4:3 (classic)", "4:3"},
		{"21:9 (cinema)", "21:9"},
	};
	obs_properties_t *to = obs_properties_create();
	obs_property_t *shape = add_list(to, "aspect", "Aspect ratio");
	for (size_t i = 0; i < sizeof(shapes) / sizeof(shapes[0]); i++)
		obs_property_list_add_string(shape, shapes[i][0], shapes[i][1]);
	obs_property_t *turn = add_list(to, "turns", "Turn");
	obs_property_list_add_string(turn, "Not turned", "0");
	obs_property_list_add_string(turn, "Right", "1");
	obs_property_list_add_string(turn, "Upside down", "2");
	obs_property_list_add_string(turn, "Left", "3");
	obs_properties_add_bool(to, "mirror", "Mirror");
	return to;
}

static obs_properties_t *get_properties(void *data)
{
	struct phonecam *p = data;
	obs_properties_t *props = obs_properties_create();
	char text[PHONECAM_TEXT] = "", says[256] = "PhoneCam isn't open on this PC.";
	LONG done;
	bool open = false;
	if (p) {
		/* OBS may not have passed on the last change yet. */
		obs_data_t *settings = obs_source_get_settings(p->source);
		update(p, settings);
		follow(p, settings);
		obs_data_release(settings);
		open = read_app(p, text, &done);
	}
	bool phone = strstr(text, "\nlens=") != NULL;
	if (phone) {
		char name[VALUE] = "", by[VALUE] = "", mode[VALUE] = "", title[VALUE] = "";
		find(text, "phone", name, VALUE);
		find(text, "by", by, VALUE);
		find(text, "now", mode, VALUE);
		readable(mode, title, VALUE);
		snprintf(says, sizeof(says), "%s by %s%s%s. These settings are the same as in the PhoneCam app.", name, by,
			 *title ? ", " : "", title);
	} else if (open) {
		snprintf(says, sizeof(says), "No phone is connected. Open PhoneCam on it to see its camera settings.");
	}
	obs_properties_add_text(props, "says", says, OBS_TEXT_INFO);
	if (!open && app_path())
		obs_properties_add_button2(props, "open", "Open PhoneCam", open_app, NULL);
	if (phone)
		obs_properties_add_group(props, "camera_group", "Camera", OBS_GROUP_NORMAL, camera_controls(text));
	if (open)
		obs_properties_add_group(props, "picture_group", "Picture", OBS_GROUP_NORMAL, picture_controls());
	obs_property_t *keep =
		obs_properties_add_bool(props, "keep", "Keep the last picture when the phone disconnects");
	obs_property_set_long_description(keep, "Otherwise the source is empty until the phone is back.");
	return props;
}

static void *create(obs_data_t *settings, obs_source_t *source)
{
	struct phonecam *p = bzalloc(sizeof(*p));
	p->source = source;
	InitializeSRWLock(&p->lock);
	p->keep = obs_data_get_bool(settings, "keep");
	for (size_t i = 0; i < KEY_COUNT; i++)
		get_value(settings, &KEYS[i], p->known[i]);
	LARGE_INTEGER per_second;
	QueryPerformanceFrequency(&per_second);
	p->ticks_per_ms = per_second.QuadPart / 1000;
	p->share = share_memory(PHONECAM_SHARE_NAME, sizeof(*p->share), &p->mapping);
	p->control = share_memory(PHONECAM_CONTROL_NAME, sizeof(*p->control), &p->control_mapping);
	if (!p->share || !p->control) {
		blog(LOG_ERROR, "[phonecam] no shared memory, error %lu", GetLastError());
		destroy(p);
		return NULL;
	}
	InterlockedExchange64(&p->share->obs_adapter, adapter());
	return p;
}

/* The newest frame's id with its textures open, or 0. Needs the graphics context. */
static int64_t newest(struct phonecam *p)
{
	struct phonecam_share *s = p->share;
	int64_t id = InterlockedOr64(&s->latest, 0);
	if (!id || !app_open(p))
		return 0;
	LONG change = (LONG)(id >> 32);
	if (change == p->change)
		return p->textures[0] ? id : 0;

	close_textures(p);
	uint32_t width = s->width, height = s->height;
	uint32_t handles[PHONECAM_TEXTURES];
	memcpy(handles, s->textures, sizeof(handles));
	/* The app clears `latest` before changing them, so an unchanged one means a clean read. */
	id = InterlockedOr64(&s->latest, 0);
	if ((LONG)(id >> 32) != change)
		return 0;
	p->change = change; /* tried once, even if it fails */
	for (int i = 0; i < PHONECAM_TEXTURES; i++) {
		p->textures[i] = gs_texture_open_shared(handles[i]);
		if (!p->textures[i]) {
			blog(LOG_ERROR, "[phonecam] can't open the app's picture; "
					"is it using another graphics card?");
			close_textures(p);
			p->change = change;
			return 0;
		}
	}
	p->width = width;
	p->height = height;
	blog(LOG_INFO, "[phonecam] receiving %ux%u", width, height);
	return id;
}

static void render(void *data, gs_effect_t *unused)
{
	UNUSED_PARAMETER(unused);
	struct phonecam *p = data;
	int64_t id = newest(p);
	const bool live = id != 0;
	if (live)
		p->last = id;
	else if (p->keep && p->textures[0])
		id = p->last;
	if (!id)
		return;
	gs_texture_t *texture = p->textures[(uint32_t)id % PHONECAM_TEXTURES];

	const bool before = gs_framebuffer_srgb_enabled();
	gs_enable_framebuffer_srgb(true);
	gs_effect_t *effect = obs_get_base_effect(OBS_EFFECT_OPAQUE);
	gs_effect_set_texture_srgb(gs_effect_get_param_by_name(effect, "image"), texture);
	while (gs_effect_loop(effect, "Draw"))
		gs_draw_sprite(texture, 0, 0, 0);
	gs_enable_framebuffer_srgb(before);

	if (!live)
		return;
	struct phonecam_frame *f = &p->share->frames[(uint32_t)id % PHONECAM_FRAMES];
	if (f->id == id)
		InterlockedCompareExchange64(&f->drawn, now(), 0);
}

static uint32_t get_width(void *data)
{
	return ((struct phonecam *)data)->width;
}

static uint32_t get_height(void *data)
{
	return ((struct phonecam *)data)->height;
}

/* OBS doesn't draw a source whose size is 0, so the first frame is noticed here. */
static void tick(void *data, float seconds)
{
	UNUSED_PARAMETER(seconds);
	struct phonecam *p = data;
	const LONG turn = InterlockedOr(&p->control->turn, 0);
	const bool open = app_open(p);
	if (turn != p->seen || open != p->was_open) {
		p->seen = turn;
		p->was_open = open;
		obs_queue_task(OBS_TASK_UI, follow_later, obs_source_get_weak_source(p->source), false);
	}
	if ((LONG)(InterlockedOr64(&p->share->latest, 0) >> 32) == p->change)
		return;
	obs_enter_graphics();
	newest(p);
	obs_leave_graphics();
}

static struct obs_source_info source = {
	.id = "phonecam",
	.type = OBS_SOURCE_TYPE_INPUT,
	.output_flags = OBS_SOURCE_VIDEO | OBS_SOURCE_CUSTOM_DRAW | OBS_SOURCE_SRGB | OBS_SOURCE_DO_NOT_DUPLICATE,
	.icon_type = OBS_ICON_TYPE_CAMERA,
	.get_name = get_name,
	.create = create,
	.destroy = destroy,
	.video_tick = tick,
	.video_render = render,
	.get_width = get_width,
	.get_height = get_height,
	.get_defaults = get_defaults,
	.get_properties = get_properties,
	.update = update,
};

bool obs_module_load(void)
{
	obs_register_source(&source);
	return true;
}
