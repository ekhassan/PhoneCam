/* SPDX-License-Identifier: GPL-2.0-or-later
 *
 * OBS source that draws the newest frame the PhoneCam app has shared. The picture stays on the
 * graphics card the whole way, and nothing is queued. */
#define COBJMACROS
#define WIN32_LEAN_AND_MEAN
#include <windows.h>
#include <d3d11.h>
#include <obs-module.h>
#include "share.h"

OBS_DECLARE_MODULE()

/* The app updates its sign of life every 200 ms or faster. */
#define DEAD_AFTER_MS 1000

struct phonecam {
	HANDLE mapping;
	struct phonecam_share *share;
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

static void *create(obs_data_t *settings, obs_source_t *source)
{
	UNUSED_PARAMETER(settings);
	UNUSED_PARAMETER(source);
	struct phonecam *p = bzalloc(sizeof(*p));
	LARGE_INTEGER per_second;
	QueryPerformanceFrequency(&per_second);
	p->ticks_per_ms = per_second.QuadPart / 1000;
	/* Whichever of the app and OBS starts first creates it, filled with zeros. */
	p->mapping = CreateFileMappingW(INVALID_HANDLE_VALUE, NULL, PAGE_READWRITE, 0, sizeof(*p->share),
					PHONECAM_SHARE_NAME);
	if (p->mapping)
		p->share = MapViewOfFile(p->mapping, FILE_MAP_READ | FILE_MAP_WRITE, 0, 0, sizeof(*p->share));
	if (!p->share) {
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
	if (!id || now() - s->alive > DEAD_AFTER_MS * p->ticks_per_ms)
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
};

bool obs_module_load(void)
{
	obs_register_source(&source);
	return true;
}
