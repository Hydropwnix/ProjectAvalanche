#import <Foundation/Foundation.h>
#import <VideoToolbox/VideoToolbox.h>

// PORT(choice): for AV1 mods, open the hardware session before sandboxing with a fixed configuration.
// The actual sequence header arrives in-band after the sandbox is active. Disc movies use VP6.
typedef struct {
    CMVideoFormatDescriptionRef format;
    VTDecompressionSessionRef session;
} SSXDecoder;

void ssx_vt_close(SSXDecoder *decoder) {
    if (decoder->session) {
        VTDecompressionSessionInvalidate(decoder->session);
        CFRelease(decoder->session);
    }
    if (decoder->format) CFRelease(decoder->format);
    free(decoder);
}

SSXDecoder *ssx_vt_open(int32_t width, int32_t height) {
    @autoreleasepool {
        if (!VTIsHardwareDecodeSupported(kCMVideoCodecType_AV1)) return NULL;
        SSXDecoder *decoder = calloc(1, sizeof(*decoder));
        if (!decoder) return NULL;
        // PORT(choice): av1C version 1, Main profile, level 4.1 (up to 1080p60), 8-bit 4:2:0.
        const uint8_t record[] = {0x81, 9, 0x0c, 0};
        NSDictionary *extensions = @{
            (__bridge NSString *)kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms:
                @{@"av1C": [NSData dataWithBytes:record length:sizeof(record)]}
        };
        NSDictionary *spec = @{(__bridge NSString *)kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder: @YES};
        NSDictionary *attrs = @{(__bridge NSString *)kCVPixelBufferPixelFormatTypeKey: @(kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange)};
        OSStatus status = CMVideoFormatDescriptionCreate(NULL, kCMVideoCodecType_AV1, width, height,
            (__bridge CFDictionaryRef)extensions, &decoder->format);
        if (!status) {
            status = VTDecompressionSessionCreate(NULL, decoder->format, (__bridge CFDictionaryRef)spec,
                (__bridge CFDictionaryRef)attrs, NULL, &decoder->session);
        }
        if (status) {
            ssx_vt_close(decoder);
            return NULL;
        }
        return decoder;
    }
}

// PORT(choice): preserve the helper's packed Y, Cb and Cr planes across platforms. VideoToolbox can
// pad individual rows and interleaves chroma.
static bool copy_planes(CVPixelBufferRef image, CMVideoDimensions dims, uint8_t *dst, size_t capacity) {
    const size_t w = dims.width, h = dims.height;
    if (!image || !w || !h || w % 2 || h % 2 || capacity != w * h + w * h / 2 ||
        CVPixelBufferGetPixelFormatType(image) != kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange ||
        CVPixelBufferGetPlaneCount(image) != 2 ||
        CVPixelBufferGetWidthOfPlane(image, 0) != w || CVPixelBufferGetHeightOfPlane(image, 0) != h ||
        CVPixelBufferGetWidthOfPlane(image, 1) != w/2 || CVPixelBufferGetHeightOfPlane(image, 1) != h/2 ||
        CVPixelBufferLockBaseAddress(image, kCVPixelBufferLock_ReadOnly) != kCVReturnSuccess) return false;
    const uint8_t *y = CVPixelBufferGetBaseAddressOfPlane(image, 0);
    const uint8_t *uv = CVPixelBufferGetBaseAddressOfPlane(image, 1);
    size_t sy = CVPixelBufferGetBytesPerRowOfPlane(image, 0);
    size_t suv = CVPixelBufferGetBytesPerRowOfPlane(image, 1);
    bool ok = y && uv && sy >= w && suv >= w;
    if (ok) {
        for (size_t r = 0; r < h; r++) memcpy(dst + r*w, y + r*sy, w);
        uint8_t *cb = dst + w*h, *cr = cb + w*h/4;
        for (size_t r = 0; r < h/2; r++) {
            const uint8_t *row = uv + r*suv;
            for (size_t x = 0; x < w/2; x++) {
                *cb++ = row[2*x];
                *cr++ = row[2*x+1];
            }
        }
    }
    CVPixelBufferUnlockBaseAddress(image, kCVPixelBufferLock_ReadOnly);
    return ok;
}

OSStatus ssx_vt_decode(SSXDecoder *decoder, const uint8_t *data, size_t length, int64_t pts,
                       uint8_t *dst, size_t capacity) {
    @autoreleasepool {
        CMBlockBufferRef buffer = NULL;
        CMSampleBufferRef sample = NULL;
        CMSampleTimingInfo timing = {kCMTimeInvalid, CMTimeMake(pts, 1000000000), kCMTimeInvalid};
        OSStatus status = CMBlockBufferCreateWithMemoryBlock(NULL, NULL, length, NULL, NULL, 0, length, 0, &buffer);
        if (!status) status = CMBlockBufferReplaceDataBytes(data, buffer, 0, length);
        if (!status) status = CMSampleBufferCreateReady(NULL, buffer, decoder->format, 1, 1, &timing, 1, &length, &sample);
        if (buffer) CFRelease(buffer);
        if (status) return status;

        // SAFETY: with both asynchronous and temporal processing flags clear, all
        // callbacks complete before decode returns. Expect one displayed frame.
        __block OSStatus result = kVTVideoDecoderBadDataErr;
        __block bool received = false;
        CMVideoDimensions dims = CMVideoFormatDescriptionGetDimensions(decoder->format);
        status = VTDecompressionSessionDecodeFrameWithOutputHandler(decoder->session, sample, 0, NULL,
            ^(OSStatus error, VTDecodeInfoFlags flags, CVImageBufferRef image, CMTime timestamp, CMTime duration) {
                (void)duration;
                if (error) result = error;
                else if (received || (flags & kVTDecodeInfo_FrameDropped) || CMTimeCompare(timestamp, timing.presentationTimeStamp) != 0 ||
                         !copy_planes(image, dims, dst, capacity)) result = kVTVideoDecoderBadDataErr;
                else result = noErr;
                received = true;
            });
        CFRelease(sample);
        return status ? status : result;
    }
}
