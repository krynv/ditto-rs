// Interface of ditto_wire.cpp: Ditto's CSendInfo as raw bytes.
#pragma once

#define SEND_INFO_SIZE 360
#define HDROP_SIZE 44

// MyEnums::eSendType
enum { SI_START = 0, SI_DATA = 1, SI_DATA_START = 2, SI_DATA_END = 3, SI_END = 4, SI_EXIT = 5, SI_REQUEST_FILES = 6 };

struct si_fields
{
	int size, type, version;
	char ip[21], computerName[17], desc[251], md5[33];
	int parameter1, parameter2;
	int manualSend, respondPort;
};

void si_make_start(unsigned char *out, const char *computerName, const char *ip, const char *desc, int manualSend, int ownPort, int connectionPort);
void si_make_format(unsigned char *out, int type, const char *formatName, int encryptedLength);
void si_make_plain(unsigned char *out, int type);
void si_set_type(unsigned char *record, int type);
int si_read(const unsigned char *record, si_fields *f);
void hdrop_make(unsigned char *out, const char *ip, const char *computerName, int respondPort);
