// Stand-in for Ditto's NewRandom.cpp, whose CNewRandom gathers entropy from Win32 calls
// (cursor position, tick count, window handles ...). The class is Ditto's own declaration
// (NewRandom.h); only its source of bytes is replaced: it hands out, in order, the bytes the
// harness was given, so that every reference message can be reproduced exactly.
#include <afx.h>
#include <stdio.h>
#include "NewRandom.h"

static const unsigned char *g_bytes = 0;
static size_t g_len = 0, g_pos = 0;

void shim_set_random(const unsigned char *bytes, size_t len)
{
	g_bytes = bytes;
	g_len = len;
	g_pos = 0;
}

size_t shim_random_used() { return g_pos; }

CNewRandom::CNewRandom() { Reset(); }
CNewRandom::~CNewRandom() { Reset(); }

void CNewRandom::Reset()
{
	memset(m_pPseudoRandom, 0, INTRAND_SIZE);
	m_dwCounter = 0;
}

void CNewRandom::Initialize() {}

void CNewRandom::GetRandomBuffer(BYTE *pBuf, DWORD dwSize)
{
	for(DWORD i = 0; i < dwSize; i++)
	{
		if(g_pos >= g_len)
		{
			fprintf(stderr, "random_shim: out of random bytes (asked for %u more)\n", dwSize - i);
			exit(3);
		}
		pBuf[i] = g_bytes[g_pos++];
	}
}
