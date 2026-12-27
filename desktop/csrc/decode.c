// A thin wrapper, so Rust needs no copy of FFmpeg's large structures.
#define COBJMACROS
#include <d3d11.h>
#include <libavcodec/avcodec.h>
#include <libavutil/hwcontext.h>
#include <libavutil/hwcontext_d3d11va.h>
#include <stdint.h>
#include <stdlib.h>

typedef struct {
	AVCodecContext *codec;
	AVPacket *packet;
	AVFrame *frame;
} Decoder;

typedef struct {
	ID3D11Texture2D *texture; // NV12 array; valid until the next call
	uint32_t slice, width, height;
	uint32_t bt601, full_range;
} Picture;

static enum AVPixelFormat pick(AVCodecContext *codec, const enum AVPixelFormat *offered)
{
	(void)codec;
	for (; *offered != AV_PIX_FMT_NONE; offered++)
		if (*offered == AV_PIX_FMT_D3D11)
			return *offered;
	return AV_PIX_FMT_NONE; // never decode on the CPU without saying so
}

void phonecam_decoder_free(Decoder *d)
{
	if (!d)
		return;
	av_frame_free(&d->frame);
	av_packet_free(&d->packet);
	avcodec_free_context(&d->codec);
	free(d);
}

Decoder *phonecam_decoder_new(ID3D11Device *device, int hevc)
{
	av_log_set_level(AV_LOG_FATAL); // errors are returned and reported by the app
	const AVCodec *codec = avcodec_find_decoder(hevc ? AV_CODEC_ID_HEVC : AV_CODEC_ID_H264);
	Decoder *d = codec ? calloc(1, sizeof *d) : NULL;
	if (!d)
		return NULL;
	d->codec = avcodec_alloc_context3(codec);
	d->packet = av_packet_alloc();
	d->frame = av_frame_alloc();
	AVBufferRef *hw = av_hwdevice_ctx_alloc(AV_HWDEVICE_TYPE_D3D11VA);
	if (!d->codec || !d->packet || !d->frame || !hw)
		goto fail;
	AVD3D11VADeviceContext *ctx = ((AVHWDeviceContext *)hw->data)->hwctx;
	ID3D11Device_AddRef(device);
	ctx->device = device;
	ctx->BindFlags = D3D11_BIND_DECODER | D3D11_BIND_SHADER_RESOURCE;
	if (av_hwdevice_ctx_init(hw) < 0)
		goto fail;
	d->codec->hw_device_ctx = hw;
	hw = NULL;
	d->codec->get_format = pick;
	d->codec->flags |= AV_CODEC_FLAG_LOW_DELAY;
	// Android encoders label their video plain Baseline, but never use the parts of it that
	// graphics cards lack.
	d->codec->hwaccel_flags |= AV_HWACCEL_FLAG_ALLOW_PROFILE_MISMATCH;
	d->codec->thread_count = 1; // frame threads would each hold back a frame
	if (avcodec_open2(d->codec, codec, NULL) < 0)
		goto fail;
	return d;
fail:
	av_buffer_unref(&hw);
	phonecam_decoder_free(d);
	return NULL;
}

// `data` must have AV_INPUT_BUFFER_PADDING_SIZE (64) zero bytes after `size`.
// Returns 1 with a picture, 0 when the decoder kept the frame back, below 0 on errors.
int phonecam_decode(Decoder *d, uint8_t *data, int size, Picture *out)
{
	d->packet->data = data;
	d->packet->size = size;
	int r = avcodec_send_packet(d->codec, d->packet);
	av_packet_unref(d->packet);
	if (r < 0)
		return r;
	r = avcodec_receive_frame(d->codec, d->frame);
	if (r == AVERROR(EAGAIN))
		return 0;
	if (r < 0)
		return r;
	const AVFrame *f = d->frame;
	if (f->format != AV_PIX_FMT_D3D11 || f->decode_error_flags)
		return AVERROR_INVALIDDATA;
	out->texture = (ID3D11Texture2D *)f->data[0];
	out->slice = (uint32_t)(intptr_t)f->data[1];
	out->width = f->width;
	out->height = f->height;
	out->full_range = f->color_range == AVCOL_RANGE_JPEG;
	out->bt601 = f->colorspace == AVCOL_SPC_UNSPECIFIED
			     ? f->height < 720
			     : f->colorspace == AVCOL_SPC_BT470BG || f->colorspace == AVCOL_SPC_SMPTE170M;
	return 1;
}
