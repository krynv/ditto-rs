// Stand-in for MFC's <afx.h>, for building Ditto's EncryptDecrypt sources on this Mac.
// Only the Windows names those sources use; nothing here changes what they compute.
#pragma once
#include <stddef.h>
#include <stdlib.h>
#include <string.h>

typedef unsigned char BYTE;
typedef unsigned short WORD;
typedef unsigned int DWORD;   // 32 bits, as on Windows (there it is `unsigned long`, which is 64 bits here)
typedef int BOOL;
typedef char TCHAR;
typedef void *HMODULE;
#ifndef TRUE
#define TRUE 1
#define FALSE 0
#endif
#define ASSERT(x) ((void)0)   // what MFC's ASSERT is in a release build

// IEncryption.h carries helpers that load the library as a DLL. They are never called here.
inline HMODULE LoadLibrary(const TCHAR *) { return 0; }
inline void *GetProcAddress(HMODULE, const char *) { return 0; }
inline BOOL FreeLibrary(HMODULE) { return FALSE; }
