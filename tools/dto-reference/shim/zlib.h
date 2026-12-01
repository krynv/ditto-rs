// zlib as Ditto sees it: on Windows its uLong is 32 bits wide, and Ditto relies on that when it
// hands out pointers to it. zlib_32.cpp passes the calls on to the zlib of this system.
#pragma once

typedef unsigned char Byte, Bytef;
typedef unsigned int uInt, uLong, uLongf;
#define Z_OK 0

int compress(Bytef *dest, uLongf *destLen, const Bytef *source, uLong sourceLen);
int uncompress(Bytef *dest, uLongf *destLen, const Bytef *source, uLong sourceLen);
uLong compressBound(uLong sourceLen);
uLong crc32(uLong crc, const Bytef *data, uInt length);
