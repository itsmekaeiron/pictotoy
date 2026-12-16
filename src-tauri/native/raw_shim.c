/* Thin C layer over LibRaw (dynamically linked, CDDL-1.0 / LGPL-2.1). Compiling against the
 * real headers keeps Rust away from LibRaw's large, version-dependent structs: only this flat
 * interface crosses the language boundary. */
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <time.h>
#include <libraw/libraw.h>

typedef struct {
  char make[64];
  char model[64];
  char lens[128];
  char artist[64];
  float iso, shutter, aperture, focal_len;
  char datetime[20]; /* EXIF "YYYY:MM:DD HH:MM:SS", empty if unknown */
  int has_gps;
  float latitude[3], longitude[3], altitude;
  char latref, longref, altref;
  int flip;
} pt_raw_info;

static void copy_str(char *dst, size_t cap, const char *src) {
  size_t n = strnlen(src, cap - 1);
  memcpy(dst, src, n);
  dst[n] = 0;
}

static int fail(libraw_data_t *lr, int code, char *err, size_t errlen) {
  snprintf(err, errlen, "%s", libraw_strerror(code));
  if (lr) libraw_close(lr);
  return code ? code : -1;
}

/* Decodes and develops a raw file into 16-bit RGB (or gray) in Rec.2020 primaries with the
 * sRGB transfer curve, oriented upright. On success *pixels is malloc'd; free with pt_raw_free. */
int pt_raw_decode(const void *buf, size_t size, unsigned short **pixels, int *width, int *height,
                  int *colors, pt_raw_info *info, char *err, size_t errlen) {
  libraw_data_t *lr = libraw_init(0);
  if (!lr) {
    snprintf(err, errlen, "LibRaw could not be initialized");
    return -1;
  }
  lr->params.use_camera_wb = 1;     /* as-shot white balance */
  lr->params.output_bps = 16;
  lr->params.output_color = 8;      /* Rec.2020: wide enough that nothing clips */
  lr->params.gamm[0] = 1.0 / 2.4;   /* sRGB transfer curve */
  lr->params.gamm[1] = 12.92;
  int rc = libraw_open_buffer(lr, buf, size);
  if (rc != LIBRAW_SUCCESS) return fail(lr, rc, err, errlen);
  rc = libraw_unpack(lr);
  if (rc != LIBRAW_SUCCESS) return fail(lr, rc, err, errlen);
  rc = libraw_dcraw_process(lr);
  if (rc != LIBRAW_SUCCESS) return fail(lr, rc, err, errlen);
  libraw_processed_image_t *img = libraw_dcraw_make_mem_image(lr, &rc);
  if (!img) return fail(lr, rc, err, errlen);
  if (img->type != LIBRAW_IMAGE_BITMAP || img->bits != 16 || (img->colors != 3 && img->colors != 1)) {
    libraw_dcraw_clear_mem(img);
    snprintf(err, errlen, "LibRaw produced an unexpected image layout");
    libraw_close(lr);
    return -1;
  }
  size_t bytes = (size_t)img->width * img->height * img->colors * 2;
  *pixels = (unsigned short *)malloc(bytes);
  if (!*pixels) {
    libraw_dcraw_clear_mem(img);
    snprintf(err, errlen, "out of memory");
    libraw_close(lr);
    return -1;
  }
  memcpy(*pixels, img->data, bytes);
  *width = img->width;
  *height = img->height;
  *colors = img->colors;
  libraw_dcraw_clear_mem(img);

  memset(info, 0, sizeof *info);
  copy_str(info->make, sizeof info->make, lr->idata.make);
  copy_str(info->model, sizeof info->model, lr->idata.model);
  copy_str(info->lens, sizeof info->lens, lr->lens.Lens);
  copy_str(info->artist, sizeof info->artist, lr->other.artist);
  info->iso = lr->other.iso_speed;
  info->shutter = lr->other.shutter;
  info->aperture = lr->other.aperture;
  info->focal_len = lr->other.focal_len;
  /* LibRaw turned the camera's local date into a time_t with mktime, so localtime undoes it. */
  if (lr->other.timestamp > 0) {
    time_t t = lr->other.timestamp;
    struct tm tm;
#ifdef _WIN32
    int ok = localtime_s(&tm, &t) == 0;
#else
    int ok = localtime_r(&t, &tm) != NULL;
#endif
    if (ok) strftime(info->datetime, sizeof info->datetime, "%Y:%m:%d %H:%M:%S", &tm);
  }
  info->flip = lr->sizes.flip;
  if (lr->other.parsed_gps.gpsparsed) {
    info->has_gps = 1;
    memcpy(info->latitude, lr->other.parsed_gps.latitude, sizeof info->latitude);
    memcpy(info->longitude, lr->other.parsed_gps.longitude, sizeof info->longitude);
    info->altitude = lr->other.parsed_gps.altitude;
    info->latref = lr->other.parsed_gps.latref;
    info->longref = lr->other.parsed_gps.longref;
    info->altref = lr->other.parsed_gps.altref;
  }
  libraw_close(lr);
  return 0;
}

void pt_raw_free(unsigned short *pixels) { free(pixels); }

const char *pt_raw_version(void) { return libraw_version(); }
