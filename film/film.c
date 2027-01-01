/* What the window needs of FFmpeg: open a photo or a video that is read through `film_read`, and get its pictures
   and its sound one after another, ready to be shown and heard. */

#include <math.h>
#include <stdlib.h>
#include <string.h>

#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/cpu.h>
#include <libavutil/display.h>
#include <libavutil/imgutils.h>
#include <libavutil/pixdesc.h>
#include <libswresample/swresample.h>
#include <libswscale/swscale.h>

/* Fills `into` with what there is from `at`. Returns how much, 0 at the end, or less than 0 if it cannot. */
typedef int (*film_read)(void *who, int64_t at, uint8_t *into, int size);

enum { END, PICTURE, SOUND };
enum { RATE = 48000, BUFFER = 1 << 18 };

/* The last piece. Its data is there until the next call. */
typedef struct {
    const uint8_t *data;
    int line, wide, tall;
    /* Where the right and the bottom of the picture have to go: 1, 0, 0, 1 if it is the right way up. */
    int turn[4];
    /* If a part of it is transparent. */
    int clear;
    /* Of sound, for two ears. */
    int samples;
    double at;
} Piece;

typedef struct {
    AVFormatContext *in;
    AVIOContext *io;
    film_read read;
    void *who;
    int64_t at, size;
    AVCodecContext *video, *audio;
    AVStream *pictures, *sounds;
    /* A photo of an iPhone is made of many tiles. */
    AVStreamGroup *tiles;
    struct SwsContext *scale;
    SwrContext *mix;
    AVFrame *frame, *whole, *shown;
    AVPacket *packet;
    uint8_t *sound;
    unsigned room;
    int most, over;
    double from;
    /* For videos with more light than a screen: what each value is in light, and back. */
    int bright;
    uint16_t light[256];
    uint8_t seen[4097];
} Film;

static int more(void *me, uint8_t *into, int size) {
    Film *f = me;
    int n = f->read(f->who, f->at, into, size);
    if (n == 0) return AVERROR_EOF;
    if (n < 0) return AVERROR_EXIT;
    f->at += n;
    return n;
}

static int64_t go(void *me, int64_t to, int from) {
    Film *f = me;
    switch (from & ~AVSEEK_FORCE) {
    case AVSEEK_SIZE: return f->size;
    case SEEK_CUR: to += f->at; break;
    case SEEK_END: to += f->size; break;
    }
    if (to < 0) return AVERROR(EINVAL);
    return f->at = to;
}

static AVCodecContext *start(const AVStream *s) {
    const AVCodec *codec = avcodec_find_decoder(s->codecpar->codec_id);
    AVCodecContext *c = codec ? avcodec_alloc_context3(codec) : NULL;
    if (!c) return NULL;
    c->pkt_timebase = s->time_base;
    c->flags |= AV_CODEC_FLAG_COPY_OPAQUE;
    /* With more, it takes twice the memory and it is not faster. */
    c->thread_count = FFMIN(av_cpu_count() + 1, 6);
    if (avcodec_parameters_to_context(c, s->codecpar) < 0 || avcodec_open2(c, codec, NULL) < 0)
        avcodec_free_context(&c);
    return c;
}

void film_close(Film *f) {
    if (!f) return;
    avcodec_free_context(&f->video);
    avcodec_free_context(&f->audio);
    sws_free_context(&f->scale);
    swr_free(&f->mix);
    av_frame_free(&f->frame);
    av_frame_free(&f->whole);
    av_frame_free(&f->shown);
    av_packet_free(&f->packet);
    av_freep(&f->sound);
    avformat_close_input(&f->in);
    if (f->io) av_freep(&f->io->buffer);
    avio_context_free(&f->io);
    av_free(f);
}

/* `most` is the longest side that is worth having. */
Film *film_open(film_read read, void *who, int64_t size, const char *name, int most, int sound) {
    av_log_set_level(AV_LOG_QUIET);
    Film *f = av_mallocz(sizeof *f);
    uint8_t *buffer = av_malloc(BUFFER);
    if (!f || !buffer) goto no;
    f->read = read;
    f->who = who;
    f->size = size;
    f->most = most;
    f->from = -1;
    f->frame = av_frame_alloc();
    f->shown = av_frame_alloc();
    f->packet = av_packet_alloc();
    f->scale = sws_alloc_context();
    f->in = avformat_alloc_context();
    f->io = avio_alloc_context(buffer, BUFFER, 0, f, more, NULL, go);
    if (!f->io) goto no;
    buffer = NULL;
    if (!f->frame || !f->shown || !f->packet || !f->scale || !f->in) goto no;
    f->scale->threads = 0;
    f->scale->flags = SWS_BILINEAR;
    f->in->pb = f->io;
    if (avformat_open_input(&f->in, name, NULL, NULL) < 0) goto no;

    for (unsigned i = 0; i < f->in->nb_stream_groups; i++) {
        AVStreamGroup *g = f->in->stream_groups[i];
        if (g->type != AV_STREAM_GROUP_PARAMS_TILE_GRID || !g->nb_streams) continue;
        if (!f->tiles || g->disposition & AV_DISPOSITION_DEFAULT) f->tiles = g;
    }
    if (f->tiles) {
        f->pictures = f->tiles->streams[0];
    } else {
        int best = av_find_best_stream(f->in, AVMEDIA_TYPE_VIDEO, -1, -1, NULL, 0);
        if (best < 0) goto no;
        f->pictures = f->in->streams[best];
        for (unsigned i = 0; sound && i < f->in->nb_streams && !f->audio; i++) {
            /* There can be more than one: the first that is understood. */
            AVStream *s = f->in->streams[i];
            if (s->codecpar->codec_type == AVMEDIA_TYPE_AUDIO && (f->audio = start(s))) f->sounds = s;
        }
    }
    f->video = start(f->pictures);
    if (!f->video) goto no;
    for (unsigned i = 0; i < f->in->nb_streams; i++) {
        AVStream *s = f->in->streams[i];
        if (!f->tiles && s != f->pictures && s != f->sounds) s->discard = AVDISCARD_ALL;
    }
    return f;
no:
    av_free(buffer);
    film_close(f);
    return NULL;
}

/* How long it is, or 0 if it does not move. */
double film_seconds(const Film *f) {
    if (f->tiles) return 0;
    if (f->in->duration > 0) return f->in->duration / (double)AV_TIME_BASE;
    return f->pictures->duration > 0 ? f->pictures->duration * av_q2d(f->pictures->time_base) : 0;
}

int film_has_sound(const Film *f) { return f->audio != NULL; }

static double moment(const Film *f, const AVStream *s, const AVFrame *frame) {
    int64_t at = frame->best_effort_timestamp;
    if (at == AV_NOPTS_VALUE) return 0;
    double first = f->in->start_time == AV_NOPTS_VALUE ? 0 : f->in->start_time / (double)AV_TIME_BASE;
    return at * av_q2d(s->time_base) - first;
}

static int sign(int32_t x) { return (x > 0x7fff) - (x < -0x7fff); }

static void turned(const Film *f, const AVFrame *frame, int turn[4]) {
    const int32_t *m = NULL;
    const AVFrameSideData *own = av_frame_get_side_data(frame, AV_FRAME_DATA_DISPLAYMATRIX);
    const AVPacketSideData *all = NULL;
    if (f->tiles)
        all = av_packet_side_data_get(f->tiles->params.tile_grid->coded_side_data,
                                      f->tiles->params.tile_grid->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    if (!all)
        all = av_packet_side_data_get(f->pictures->codecpar->coded_side_data,
                                      f->pictures->codecpar->nb_coded_side_data, AV_PKT_DATA_DISPLAYMATRIX);
    if (own && own->size >= 36) m = (const int32_t *)own->data;
    else if (all && all->size >= 36) m = (const int32_t *)all->data;
    turn[0] = m ? sign(m[0]) : 1;
    turn[1] = m ? sign(m[1]) : 0;
    turn[2] = m ? sign(m[3]) : 0;
    turn[3] = m ? sign(m[4]) : 1;
    /* Only quarters of a turn. */
    if (abs(turn[0]) + abs(turn[1]) != 1 || abs(turn[2]) + abs(turn[3]) != 1 || abs(turn[0]) != abs(turn[3])) {
        turn[0] = turn[3] = 1;
        turn[1] = turn[2] = 0;
    }
}

/* How much light a value is. */
static double light(int kind, double v) {
    if (kind == AVCOL_TRC_SMPTE2084) {
        /* 1 is a white paper. */
        double x = pow(v, 1 / 78.84375);
        return pow(FFMAX(x - 0.8359375, 0) / (18.8515625 - 18.6875 * x), 1 / 0.1593017578125) * 10000 / 203;
    }
    /* As an iPhone makes the small pictures of its own videos: it was measured with them. */
    return pow(v <= 0.5 ? v * v / 3 : (exp((v - 0.55991073) / 0.17883277) + 0.28466892) / 12, 0.9);
}

/* FFmpeg can do it too, but it takes longer than understanding the video. */
static void dim(Film *f, AVFrame *to, int kind) {
    if (f->bright != kind) {
        f->bright = kind;
        for (int i = 0; i < 256; i++) {
            /* What is brighter than a third has to fit in the rest. */
            double x = light(kind, i / 255.0), y = x < 0.3 ? x : 1 - 0.7 * exp((0.3 - x) / 0.7);
            f->light[i] = (uint16_t)(y * 4096 + 0.5);
        }
        for (int i = 0; i <= 4096; i++) {
            double x = i / 4096.0;
            f->seen[i] = (uint8_t)((x < 0.0031308 ? 12.92 * x : 1.055 * pow(x, 1 / 2.4) - 0.055) * 255 + 0.5);
        }
    }
    for (int y = 0; y < to->height; y++) {
        uint8_t *at = to->data[0] + y * to->linesize[0];
        for (int x = 0; x < to->width; x++, at += 4) {
            /* The greens and the reds of these videos are more intense than the ones of a screen. */
            int r = f->light[at[0]], g = f->light[at[1]], b = f->light[at[2]];
            at[0] = f->seen[av_clip((6801 * r - 2407 * g - 298 * b) >> 12, 0, 4096)];
            at[1] = f->seen[av_clip((-510 * r + 4640 * g - 34 * b) >> 12, 0, 4096)];
            at[2] = f->seen[av_clip((-74 * r - 412 * g + 4582 * b) >> 12, 0, 4096)];
        }
    }
}

/* In the size that is needed, and with the colours of a screen. */
static int show(Film *f, AVFrame *from, Piece *out) {
    int longest = FFMAX(from->width, from->height);
    double part = longest > f->most ? f->most / (double)longest : 1;
    AVFrame *to = f->shown;
    av_frame_unref(to);
    to->width = FFMAX(1, (int)(from->width * part + 0.5));
    to->height = FFMAX(1, (int)(from->height * part + 0.5));
    to->format = AV_PIX_FMT_RGBA;
    to->color_range = AVCOL_RANGE_JPEG;
    to->colorspace = AVCOL_SPC_RGB;
    to->color_primaries = from->color_primaries;
    to->color_trc = from->color_trc;
    if (from->colorspace == AVCOL_SPC_UNSPECIFIED)
        from->colorspace = from->height >= 720 ? AVCOL_SPC_BT709 : AVCOL_SPC_SMPTE170M;
    if (av_frame_get_buffer(to, 0) < 0 || sws_scale_frame(f->scale, to, from) < 0) return -1;
    if (from->color_trc == AVCOL_TRC_ARIB_STD_B67 || from->color_trc == AVCOL_TRC_SMPTE2084) dim(f, to, from->color_trc);
    const AVPixFmtDescriptor *about = av_pix_fmt_desc_get(from->format);
    out->data = to->data[0];
    out->line = to->linesize[0];
    out->wide = to->width;
    out->tall = to->height;
    out->clear = about && (about->flags & (AV_PIX_FMT_FLAG_ALPHA | AV_PIX_FMT_FLAG_PAL)) != 0;
    turned(f, from, out->turn);
    return PICTURE;
}

static int put(Film *f, const AVFrame *tile) {
    const AVStreamGroupTileGrid *grid = f->tiles->params.tile_grid;
    if (!f->whole) {
        f->whole = av_frame_alloc();
        if (!f->whole) return -1;
        f->whole->format = tile->format;
        f->whole->width = grid->coded_width;
        f->whole->height = grid->coded_height;
        if (av_frame_copy_props(f->whole, tile) < 0 || av_frame_get_buffer(f->whole, 0) < 0) return -1;
    }
    const AVPixFmtDescriptor *about = av_pix_fmt_desc_get(tile->format);
    if (tile->format != f->whole->format || !about) return -1;
    int which = (int)(intptr_t)tile->opaque;
    for (unsigned i = 0; i < grid->nb_tiles; i++) {
        int x = grid->offsets[i].horizontal, y = grid->offsets[i].vertical;
        if ((int)grid->offsets[i].idx != which || x < 0 || y < 0) continue;
        int wide = FFMIN(tile->width, grid->coded_width - x), tall = FFMIN(tile->height, grid->coded_height - y);
        if (wide <= 0 || tall <= 0) continue;
        for (int p = 0; p < av_pix_fmt_count_planes(tile->format); p++) {
            int sy = p == 1 || p == 2 ? about->log2_chroma_h : 0;
            int skip = av_image_get_linesize(tile->format, x, p), bytes = av_image_get_linesize(tile->format, wide, p);
            if (skip < 0 || bytes < 0) return -1;
            av_image_copy_plane(f->whole->data[p] + (y >> sy) * f->whole->linesize[p] + skip, f->whole->linesize[p],
                                tile->data[p], tile->linesize[p], bytes, AV_CEIL_RSHIFT(tall, sy));
        }
    }
    return 0;
}

static int hear(Film *f, Piece *out) {
    AVFrame *a = f->frame;
    if (!f->mix) {
        const AVChannelLayout two = AV_CHANNEL_LAYOUT_STEREO;
        if (swr_alloc_set_opts2(&f->mix, &two, AV_SAMPLE_FMT_S16, RATE, &a->ch_layout, a->format, a->sample_rate, 0,
                                NULL) < 0 || swr_init(f->mix) < 0)
            return -1;
    }
    int room = swr_get_out_samples(f->mix, a->nb_samples);
    if (room < 0) return -1;
    av_fast_malloc(&f->sound, &f->room, (size_t)room * 4 + 4);
    if (!f->sound) return -1;
    int n = swr_convert(f->mix, &f->sound, room, (const uint8_t **)a->extended_data, a->nb_samples);
    if (n < 0) return -1;
    out->data = f->sound;
    out->samples = n;
    return SOUND;
}

static int whole(Film *f, Piece *out) {
    const AVStreamGroupTileGrid *grid = f->tiles->params.tile_grid;
    if (!f->whole) return END;
    f->whole->crop_left = grid->horizontal_offset;
    f->whole->crop_top = grid->vertical_offset;
    f->whole->crop_right = grid->coded_width - grid->horizontal_offset - grid->width;
    f->whole->crop_bottom = grid->coded_height - grid->vertical_offset - grid->height;
    av_frame_apply_cropping(f->whole, AV_FRAME_CROP_UNALIGNED);
    int kind = show(f, f->whole, out);
    av_frame_free(&f->whole);
    return kind;
}

/* The next piece: END, PICTURE or SOUND. Less than 0 if there is something that cannot be understood. The pictures
   before `late` are passed by. */
int film_next(Film *f, Piece *out, double late) {
    for (;;) {
        memset(out, 0, sizeof *out);
        av_frame_unref(f->frame);
        int video = avcodec_receive_frame(f->video, f->frame);
        if (video == 0 && f->tiles) {
            if (put(f, f->frame) < 0) return -1;
            continue;
        }
        if (video == 0) {
            out->at = moment(f, f->pictures, f->frame);
            /* After going to another moment, the ones before it are only needed to understand it. */
            if (out->at + 0.001 < f->from || out->at < late) continue;
            f->from = -1;
            return show(f, f->frame, out);
        }
        if (video != AVERROR(EAGAIN) && video != AVERROR_EOF) return -1;
        int audio = f->audio ? avcodec_receive_frame(f->audio, f->frame) : AVERROR_EOF;
        if (audio == 0) {
            out->at = moment(f, f->sounds, f->frame);
            if (out->at < f->from) continue;
            return hear(f, out);
        }
        if (f->over) return f->tiles ? whole(f, out) : END;

        int read = av_read_frame(f->in, f->packet);
        if (read == AVERROR_EXIT) return -1;
        if (read < 0) {
            f->over = 1;
            avcodec_send_packet(f->video, NULL);
            if (f->audio) avcodec_send_packet(f->audio, NULL);
            continue;
        }
        const AVStream *s = f->in->streams[f->packet->stream_index];
        if (f->tiles) {
            for (unsigned i = 0; i < f->tiles->nb_streams; i++) {
                if (f->tiles->streams[i] != s) continue;
                f->packet->opaque = (void *)(intptr_t)i;
                if (avcodec_send_packet(f->video, f->packet) < 0) return -1;
            }
        } else if (s == f->pictures) {
            /* One that is broken is not the end of it. */
            avcodec_send_packet(f->video, f->packet);
        } else if (s == f->sounds) {
            avcodec_send_packet(f->audio, f->packet);
        }
        av_packet_unref(f->packet);
    }
}

int film_go(Film *f, double at) {
    int64_t first = f->in->start_time == AV_NOPTS_VALUE ? 0 : f->in->start_time;
    int64_t to = (int64_t)(at * AV_TIME_BASE) + first;
    if (avformat_seek_file(f->in, -1, INT64_MIN, to, to, 0) < 0) return -1;
    avcodec_flush_buffers(f->video);
    if (f->audio) avcodec_flush_buffers(f->audio);
    f->over = 0;
    f->from = at;
    return 0;
}
