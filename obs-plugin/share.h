/* SPDX-License-Identifier: Apache-2.0
 *
 * The memory the PhoneCam app and its OBS plugin share. desktop/src/share.rs mirrors it.
 * The app writes everything except `obs_adapter` and `drawn`. */
#pragma once
#include <stdint.h>

#define PHONECAM_SHARE_NAME L"Local\\PhoneCam.1"
#define PHONECAM_TEXTURES 3
#define PHONECAM_FRAMES 64

/* Times are QueryPerformanceCounter ticks. */
struct phonecam_frame {
	volatile int64_t id;
	int64_t captured; /* start of exposure, 0 if unknown */
	int64_t sent;     /* left the phone, 0 if unknown */
	int64_t received;
	int64_t ready;          /* finished on the graphics card */
	volatile int64_t drawn; /* first drawn by OBS, 0 if not yet */
};

struct phonecam_share {
	/* Newest frame, 0 for none. The high half counts changes of `textures`, the low half
	 * counts frames; frame n is in textures[n % PHONECAM_TEXTURES]. Written last. */
	volatile int64_t latest;
	/* The app updates this at least every 200 ms. */
	volatile int64_t alive;
	/* The graphics card OBS uses (LUID), 0 if unknown. */
	volatile int64_t obs_adapter;
	uint32_t width, height;
	uint32_t textures[PHONECAM_TEXTURES];
	uint32_t reserved;
	struct phonecam_frame frames[PHONECAM_FRAMES];
};
