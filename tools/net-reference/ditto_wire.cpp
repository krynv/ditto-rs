// CSendInfo records made and read with Ditto's own class (src/ServerDefines.h), filled in the
// way Client.cpp fills them. Everything is passed in and out as raw bytes, so the rest of the
// harness never depends on how this file is compiled.
#include <stddef.h>
#include <string.h>

typedef char CHAR;                    // winnt.h
#define MAX_COMPUTERNAME_LENGTH 15    // winbase.h

// `long` is 32 bits in every Windows build of Ditto (layout.sh prints the record layouts of
// the Microsoft compiler) and 64 bits on a Mac or under Linux. Make it 32 bits for Ditto's
// header only.
#define long int
#include "ServerDefines.h"
#undef long

#include "ditto_wire.h"

// The layout clang reports for the MSVC ABI, 32 and 64 bit alike (layout.sh).
static_assert(sizeof(CSendInfo) == 360, "sizeof(CSendInfo)");
static_assert(offsetof(CSendInfo, m_nSize) == 0, "m_nSize");
static_assert(offsetof(CSendInfo, m_Type) == 4, "m_Type");
static_assert(offsetof(CSendInfo, m_nVersion) == 8, "m_nVersion");
static_assert(offsetof(CSendInfo, m_cIP) == 12, "m_cIP");
static_assert(offsetof(CSendInfo, m_cComputerName) == 32, "m_cComputerName");
static_assert(offsetof(CSendInfo, m_cDesc) == 48, "m_cDesc");
static_assert(offsetof(CSendInfo, m_lParameter1) == 300, "m_lParameter1");
static_assert(offsetof(CSendInfo, m_lParameter2) == 304, "m_lParameter2");
static_assert(offsetof(CSendInfo, m_md5) == 308, "m_md5");
static_assert(offsetof(CSendInfo, m_manualSend) == 340, "m_manualSend");
static_assert(offsetof(CSendInfo, m_respondPort) == 342, "m_respondPort");
static_assert(offsetof(CSendInfo, m_cExtra) == 344, "m_cExtra");
static_assert(sizeof(CDittoCF_HDROP) == 44, "sizeof(CDittoCF_HDROP)");
static_assert(offsetof(CDittoCF_HDROP, m_cComputerName) == 25, "CDittoCF_HDROP::m_cComputerName");
static_assert(offsetof(CDittoCF_HDROP, respondPort) == 42, "CDittoCF_HDROP::respondPort");
static_assert(SEND_INFO_SIZE == sizeof(CSendInfo), "SEND_INFO_SIZE");

// CClient::SendItem, up to the first SendCSendData.
void si_make_start(unsigned char *out, const char *computerName, const char *ip, const char *desc, int manualSend, int ownPort, int connectionPort)
{
	CSendInfo Info;

	Info.m_manualSend = manualSend;

	////only send a response port if it's different than the default
	if (ownPort != 23443 || connectionPort != 23443)
	{
		Info.m_respondPort = ownPort;
	}

	strncpy(Info.m_cComputerName, computerName, sizeof(Info.m_cComputerName));
	strncpy(Info.m_cIP, ip, sizeof(Info.m_cIP));
	strncpy(Info.m_cDesc, desc, sizeof(Info.m_cDesc));

	Info.m_cDesc[sizeof(Info.m_cDesc)-1] = 0;
	Info.m_cComputerName[sizeof(Info.m_cComputerName)-1] = 0;
	Info.m_cIP[sizeof(Info.m_cIP)-1] = 0;

	Info.m_Type = MyEnums::START;   // CSendSocket::SendCSendData
	memcpy(out, &Info, sizeof(Info));
}

// CClient::SendClipFormat: the record sent as DATA_START and again as DATA_END.
void si_make_format(unsigned char *out, int type, const char *formatName, int encryptedLength)
{
	CSendInfo Info;

	Info.m_lParameter1 = encryptedLength;
	strncpy(Info.m_cDesc, formatName, sizeof(Info.m_cDesc));
	Info.m_cDesc[sizeof(Info.m_cDesc)-1] = 0;

	Info.m_Type = (MyEnums::eSendType)type;
	memcpy(out, &Info, sizeof(Info));
}

// A freshly constructed CSendInfo with only its type set (CClient::CloseConnection sends
// one as EXIT).
void si_make_plain(unsigned char *out, int type)
{
	CSendInfo Info;
	Info.m_Type = (MyEnums::eSendType)type;
	memcpy(out, &Info, sizeof(Info));
}

// CSendSocket::SendCSendData sets the type of the record it is given.
void si_set_type(unsigned char *record, int type)
{
	CSendInfo Info;
	memcpy(&Info, record, sizeof(Info));
	Info.m_Type = (MyEnums::eSendType)type;
	memcpy(record, &Info, sizeof(Info));
}

// CRecieveSocket::RecieveCSendInfo: copy the decrypted bytes into the class and check its size.
int si_read(const unsigned char *record, si_fields *f)
{
	CSendInfo Info;
	memcpy(&Info, record, sizeof(CSendInfo));
	f->size = Info.m_nSize;
	f->type = (int)Info.m_Type;
	f->version = Info.m_nVersion;
	memcpy(f->ip, Info.m_cIP, sizeof(Info.m_cIP));
	f->ip[sizeof(Info.m_cIP)] = 0;
	memcpy(f->computerName, Info.m_cComputerName, sizeof(Info.m_cComputerName));
	f->computerName[sizeof(Info.m_cComputerName)] = 0;
	memcpy(f->desc, Info.m_cDesc, sizeof(Info.m_cDesc));
	f->desc[sizeof(Info.m_cDesc)] = 0;
	f->parameter1 = Info.m_lParameter1;
	f->parameter2 = Info.m_lParameter2;
	memcpy(f->md5, Info.m_md5, sizeof(Info.m_md5));
	f->md5[sizeof(Info.m_md5)] = 0;
	f->manualSend = Info.m_manualSend;
	f->respondPort = Info.m_respondPort;
	return Info.m_nSize == sizeof(CSendInfo);
}

// CServer::AddRemoteCF_HDROPFormat: the "Ditto Remote CF_HDROP" record.
void hdrop_make(unsigned char *out, const char *ip, const char *computerName, int respondPort)
{
	CDittoCF_HDROP Drop;
	Drop.respondPort = respondPort;
	strncpy(Drop.m_cIP, ip, sizeof(Drop.m_cIP)-1);
	strncpy(Drop.m_cComputerName, computerName, sizeof(Drop.m_cComputerName)-1);
	memcpy(out, &Drop, sizeof(Drop));
}
