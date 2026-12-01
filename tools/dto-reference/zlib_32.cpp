// The functions of shim/zlib.h, by way of the zlib of this system, whose uLong is 64 bits wide.
// They differ in that from zlib's own, so the two can stand side by side.
#include <zlib.h>

int compress(unsigned char *dest, unsigned int *destLen, const unsigned char *source, unsigned int sourceLen)
{
	uLongf length = *destLen;
	int result = compress(dest, &length, source, (uLong)sourceLen);
	*destLen = (unsigned int)length;
	return result;
}

int uncompress(unsigned char *dest, unsigned int *destLen, const unsigned char *source, unsigned int sourceLen)
{
	uLongf length = *destLen;
	int result = uncompress(dest, &length, source, (uLong)sourceLen);
	*destLen = (unsigned int)length;
	return result;
}

unsigned int compressBound(unsigned int sourceLen)
{
	return (unsigned int)compressBound((uLong)sourceLen);
}

unsigned int crc32(unsigned int crc, const unsigned char *data, unsigned int length)
{
	return (unsigned int)crc32((uLong)crc, data, (uInt)length);
}
