/* Thin C layer over the libjxl encoder (BSD-3-Clause, dynamically linked). Compiled against the
 * real headers so JxlBasicInfo and friends never need to be mirrored in Rust. */
#include <stdlib.h>
#include <string.h>
#include <stdio.h>
#include <jxl/encode.h>
#include <jxl/thread_parallel_runner.h>

/* sample: 0 = uint8, 1 = uint16, 2 = float32. channels: 1 gray, 2 gray+alpha, 3 RGB, 4 RGBA. */
int pt_jxl_encode(const void *pixels, size_t pixels_len, unsigned width, unsigned height, unsigned channels,
                  int sample, unsigned bits, int lossless, float quality, int effort,
                  const unsigned char *icc, size_t icc_len,
                  const unsigned char *exif, size_t exif_len, const unsigned char *xmp, size_t xmp_len,
                  unsigned char **out, size_t *out_len, char *err, size_t errlen) {
  *out = NULL;
  *out_len = 0;
  JxlEncoder *enc = JxlEncoderCreate(NULL);
  void *runner = JxlThreadParallelRunnerCreate(NULL, JxlThreadParallelRunnerDefaultNumWorkerThreads());
  int ok = 0;
  const char *what = "";
#define CHECK(call, label)                                                                         \
  if ((call) != JXL_ENC_SUCCESS) {                                                                 \
    what = label;                                                                                  \
    goto done;                                                                                     \
  }
  if (!enc || !runner) {
    what = "initialization";
    goto done;
  }
  CHECK(JxlEncoderSetParallelRunner(enc, JxlThreadParallelRunner, runner), "parallel runner");
  if (exif_len || xmp_len) CHECK(JxlEncoderUseBoxes(enc), "boxes");

  int alpha = channels == 2 || channels == 4;
  int color = channels >= 3 ? 3 : 1;
  JxlBasicInfo info;
  JxlEncoderInitBasicInfo(&info);
  info.xsize = width;
  info.ysize = height;
  info.bits_per_sample = bits;
  info.exponent_bits_per_sample = sample == 2 ? 8 : 0;
  info.num_color_channels = color;
  info.num_extra_channels = alpha ? 1 : 0;
  info.alpha_bits = alpha ? bits : 0;
  info.alpha_exponent_bits = alpha && sample == 2 ? 8 : 0;
  info.uses_original_profile = lossless ? JXL_TRUE : JXL_FALSE;
  CHECK(JxlEncoderSetBasicInfo(enc, &info), "image header");
  if (alpha) {
    JxlExtraChannelInfo ec;
    JxlEncoderInitExtraChannelInfo(JXL_CHANNEL_ALPHA, &ec);
    ec.bits_per_sample = bits;
    ec.exponent_bits_per_sample = sample == 2 ? 8 : 0;
    CHECK(JxlEncoderSetExtraChannelInfo(enc, 0, &ec), "alpha channel");
  }
  if (icc && icc_len) {
    CHECK(JxlEncoderSetICCProfile(enc, icc, icc_len), "ICC profile");
  } else {
    JxlColorEncoding ce;
    JxlColorEncodingSetToSRGB(&ce, color == 1);
    CHECK(JxlEncoderSetColorEncoding(enc, &ce), "color encoding");
  }

  JxlEncoderFrameSettings *fs = JxlEncoderFrameSettingsCreate(enc, NULL);
  if (!fs) {
    what = "frame settings";
    goto done;
  }
  CHECK(JxlEncoderFrameSettingsSetOption(fs, JXL_ENC_FRAME_SETTING_EFFORT, effort), "effort");
  /* Keep the color under fully transparent pixels, as the other encoders do. */
  if (alpha) CHECK(JxlEncoderFrameSettingsSetOption(fs, JXL_ENC_FRAME_SETTING_KEEP_INVISIBLE, 1), "keep invisible");
  if (lossless) {
    CHECK(JxlEncoderSetFrameLossless(fs, JXL_TRUE), "lossless mode");
  } else {
    CHECK(JxlEncoderSetFrameDistance(fs, JxlEncoderDistanceFromQuality(quality)), "quality");
  }
  if (exif_len) CHECK(JxlEncoderAddBox(enc, "Exif", exif, exif_len, JXL_FALSE), "EXIF");
  if (xmp_len) CHECK(JxlEncoderAddBox(enc, "xml ", xmp, xmp_len, JXL_FALSE), "XMP");
  if (exif_len || xmp_len) JxlEncoderCloseBoxes(enc);

  JxlPixelFormat pf = {channels, sample == 0 ? JXL_TYPE_UINT8 : sample == 1 ? JXL_TYPE_UINT16 : JXL_TYPE_FLOAT,
                       JXL_NATIVE_ENDIAN, 0};
  CHECK(JxlEncoderAddImageFrame(fs, &pf, pixels, pixels_len), "pixels");
  JxlEncoderCloseInput(enc);

  size_t cap = 1 << 16, used = 0;
  unsigned char *buf = (unsigned char *)malloc(cap);
  for (;;) {
    if (!buf) {
      what = "out of memory";
      goto done;
    }
    unsigned char *next = buf + used;
    size_t avail = cap - used;
    JxlEncoderStatus st = JxlEncoderProcessOutput(enc, &next, &avail);
    used = next - buf;
    if (st == JXL_ENC_SUCCESS) break;
    if (st != JXL_ENC_NEED_MORE_OUTPUT) {
      free(buf);
      what = "compression";
      goto done;
    }
    cap *= 2;
    unsigned char *grown = (unsigned char *)realloc(buf, cap);
    if (!grown) free(buf);
    buf = grown;
  }
  *out = buf;
  *out_len = used;
  ok = 1;
done:
  if (!ok) {
    int code = enc ? (int)JxlEncoderGetError(enc) : -1;
    snprintf(err, errlen, "libjxl failed at %s (error %d)", what, code);
  }
  if (runner) JxlThreadParallelRunnerDestroy(runner);
  if (enc) JxlEncoderDestroy(enc);
  return ok ? 0 : -1;
}

void pt_jxl_free(unsigned char *p) { free(p); }

unsigned pt_jxl_version(void) { return JxlEncoderVersion(); }
