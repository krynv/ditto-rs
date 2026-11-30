// How the Microsoft compiler lays out the records Ditto writes to the network, asked of
// clang (see layout.sh). The classes are Ditto's own (src/ServerDefines.h); only the Windows
// names they use are stood in for, with the values the Windows SDK gives them.

typedef char CHAR;                      // winnt.h
#define MAX_COMPUTERNAME_LENGTH 15      // winbase.h
extern "C" void *memset(void *, int, decltype(sizeof(0)));

#include "ServerDefines.h"

// What crates/ditto-core/src/net/wire.rs relies on. `long` is 32 bits in both Windows ABIs.
static_assert(sizeof(long) == 4, "long");
static_assert(sizeof(MyEnums::eSendType) == 4, "eSendType");
static_assert(sizeof(CSendInfo) == 360, "CSendInfo");
static_assert(sizeof(CDittoCF_HDROP) == 44, "CDittoCF_HDROP");
// ENCRYPTED_SIZE_CSENDINFO in RecieveSocket.cpp: the 140-byte header of CEncryption and the
// record padded up to the next 16 bytes.
static_assert(140 + (sizeof(CSendInfo) / 16 + 1) * 16 == 508, "ENCRYPTED_SIZE_CSENDINFO");

// Makes the compiler work the layouts out, so that it prints them.
int probe()
{
	CSendInfo info;
	CDittoCF_HDROP drop;
	return sizeof(info) + sizeof(drop) + (int)MyEnums::REQUEST_FILES;
}
