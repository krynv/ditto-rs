// Reference harness around Ditto's own code.
//
// Ditto's code, compiled unchanged: CEncryption (EncryptDecrypt/Encryption.cpp, rijndael.cpp,
// sha2.cpp, MemUtil.cpp) and the CSendInfo class (src/ServerDefines.h, through ditto_wire.cpp).
// Written here: the order in which a connection uses them, transcribed from Client.cpp
// (SendItem, SendClipFormat, CloseConnection), SendSocket.cpp, RecieveSocket.cpp and
// Server.cpp (RunThread and the On... handlers). The source lines are quoted in comments.
// These commands work on files, so that every byte can be made again and compared.
// The commands that use a socket are in harness_net.cpp; there SendSocket.cpp and
// RecieveSocket.cpp themselves do the sending and receiving.
//
//   harness enc <password> <random-hex> <in> <out>
//       Encrypt a file. The 64 random bytes (master seed 16, IV 16, master seed 2 32) are
//       given in hex, so the result can be reproduced.
//   harness dec <password> <in> <out>
//       Decrypt a file; exit 1 if Ditto's code refuses it.
//   harness sendinfo-start <out> <computer> <ip> <desc> <manual> <ownPort> <connectionPort>
//   harness sendinfo-format <out> <type> <formatName> <encryptedLength>
//   harness sendinfo-plain <out> <type>
//       Write the 360 bytes of a CSendInfo as Client.cpp fills it.
//   harness sendinfo-dump <in>
//       Print the fields of a 360-byte CSendInfo as Ditto's class sees them.
//   harness session-send <out> <password> <ownPort> <connectionPort> <computer> <ip>
//           { clip <desc> <manual> { fmt <formatName> <file> }... }...
//       Write the bytes a Ditto client sends for these clips over one connection. The random
//       bytes of the n-th encrypted message (counting from 0) are (n*131 + i*29 + 7) % 251.
//   harness session-recv <in> <password>[,<receive password>...]
//       Read such a byte stream the way a Ditto server does and print what it keeps.
//   harness net-send ... and harness net-recv ...
//       The same over a socket on 127.0.0.1: see harness_net.cpp.
//   harness files-request ..., files-serve ..., files-answer ... and files-question ...
//       Copied files: see harness_files.cpp.
#include <afx.h>
#include <stdio.h>
#include <string>
#include <vector>
#include "Encryption.h"
#include "sha2.h"
#include "ditto_wire.h"
#include "harness.h"

bool read_file(const char *path, Bytes &out)
{
	FILE *f = fopen(path, "rb");
	if(!f) return false;
	unsigned char buf[65536];
	size_t n;
	while((n = fread(buf, 1, sizeof(buf), f)) > 0) out.insert(out.end(), buf, buf + n);
	fclose(f);
	return true;
}

static bool write_file(const char *path, const unsigned char *data, size_t len)
{
	FILE *f = fopen(path, "wb");
	if(!f) return false;
	bool ok = fwrite(data, 1, len, f) == len;
	fclose(f);
	return ok;
}

static bool from_hex(const char *hex, Bytes &out)
{
	size_t n = strlen(hex);
	if(n % 2) return false;
	for(size_t i = 0; i < n; i += 2)
	{
		unsigned int v;
		if(sscanf(hex + i, "%2x", &v) != 1) return false;
		out.push_back((unsigned char)v);
	}
	return true;
}

std::string to_hex(const unsigned char *data, size_t len)
{
	static const char digits[] = "0123456789abcdef";
	std::string s;
	for(size_t i = 0; i < len; i++) { s += digits[data[i] >> 4]; s += digits[data[i] & 15]; }
	return s;
}

std::string hex_of(const char *text) { return to_hex((const unsigned char *)text, strlen(text)); }

std::string sha256_hex(const unsigned char *data, size_t len)
{
	unsigned char hash[32];
	sha256_ctx ctx;
	sha256_begin(&ctx);
	sha256_hash(data, (unsigned long)len, &ctx);
	sha256_end(hash, &ctx);
	return to_hex(hash, 32);
}

static void test_random(int message, unsigned char out[64])
{
	for(int i = 0; i < 64; i++) out[i] = (unsigned char)((message * 131 + i * 29 + 7) % 251);
}

// ---- the sending side ---------------------------------------------------------------------

struct Sender
{
	Bytes stream;          // what would be written to the socket
	int messages;          // encrypted messages so far (selects the random bytes)
	const char *password;  // CGetSetOptions::m_csPassword
	CEncryption encryptor; // CSendSocket::m_pEncryptor

	// m_pEncryptor->Encrypt(...), with reproducible random bytes
	bool encrypt(const unsigned char *data, int len, unsigned char *&out, int &outLen)
	{
		unsigned char random[64];
		test_random(messages, random);
		shim_set_random(random, sizeof(random));
		if(!encryptor.Encrypt(data, len, password, out, outLen)) return false; // no random bytes were drawn
		messages++;
		return true;
	}

	// CSendSocket::SendExactSize(pData, lLength, bEncrypt)
	bool SendExactSize(const unsigned char *pData, int lLength, bool bEncrypt)
	{
		if(!bEncrypt)
		{
			stream.insert(stream.end(), pData, pData + lLength);
			return true;
		}
		unsigned char *pOutput = NULL;
		int nLenOutput = 0;
		if(!encrypt(pData, lLength, pOutput, nLenOutput)) return false;
		stream.insert(stream.end(), pOutput, pOutput + nLenOutput);
		encryptor.FreeBuffer(pOutput);
		return true;
	}

	// CSendSocket::SendCSendData: "data.m_Type = type; return SendExactSize((char *)&data, sizeof(CSendInfo), true);"
	bool SendCSendData(unsigned char *record, int type)
	{
		si_set_type(record, type);
		return SendExactSize(record, SEND_INFO_SIZE, true);
	}

	// CClient::SendClipFormat
	bool SendClipFormat(const char *formatName, const Bytes &data)
	{
		unsigned char Info[SEND_INFO_SIZE];
		unsigned char *pOutput = NULL;
		int nLenOutput = 0;
		// "if(m_SendSocket.m_pEncryptor->Encrypt((UCHAR*)pvData, (int)length, CGetSetOptions::m_csPassword, pOutput, nLenOutput))"
		if(!encrypt(data.data(), (int)data.size(), pOutput, nLenOutput))
		{
			return false; // "Failed to encrypt data": nothing is sent for this format
		}
		// "Info.m_lParameter1 = nLenOutput;" and the format name in m_cDesc
		si_make_format(Info, SI_DATA_START, formatName, nLenOutput);
		if(!SendCSendData(Info, SI_DATA_START)) return false;
		// "m_SendSocket.SendExactSize((char*)pOutput, nLenOutput, false);"
		SendExactSize(pOutput, nLenOutput, false);
		encryptor.FreeBuffer(pOutput);
		// "if(m_SendSocket.SendCSendData(Info, MyEnums::DATA_END) == FALSE)"
		return SendCSendData(Info, SI_DATA_END);
	}
};

static int session_send(int argc, char **argv)
{
	if(argc < 8) return 2;
	const char *outPath = argv[2];
	Sender s;
	s.messages = 0;
	s.password = argv[3];
	int ownPort = atoi(argv[4]), connectionPort = atoi(argv[5]);
	const char *computer = argv[6], *ip = argv[7];
	int i = 8;
	while(i < argc)
	{
		if(strcmp(argv[i], "clip") != 0 || i + 2 >= argc) { fprintf(stderr, "expected: clip <desc> <manual>\n"); return 2; }
		const char *desc = argv[i + 1];
		int manual = atoi(argv[i + 2]);
		i += 3;

		// CClient::SendItem
		unsigned char Info[SEND_INFO_SIZE];
		si_make_start(Info, computer, ip, desc, manual, ownPort, connectionPort);
		if(!s.SendCSendData(Info, SI_START)) return 1;
		while(i < argc && strcmp(argv[i], "fmt") == 0)
		{
			if(i + 2 >= argc) { fprintf(stderr, "expected: fmt <formatName> <file>\n"); return 2; }
			Bytes data;
			if(!read_file(argv[i + 2], data)) { fprintf(stderr, "cannot read %s\n", argv[i + 2]); return 2; }
			s.SendClipFormat(argv[i + 1], data); // SendItem ignores the result
			i += 3;
		}
		if(!s.SendCSendData(Info, SI_END)) return 1;
	}
	// CClient::CloseConnection: "CSendInfo Info; m_SendSocket.SendCSendData(Info, MyEnums::EXIT);"
	unsigned char Exit[SEND_INFO_SIZE];
	si_make_plain(Exit, SI_EXIT);
	if(!s.SendCSendData(Exit, SI_EXIT)) return 1;
	return write_file(outPath, s.stream.data(), s.stream.size()) ? 0 : 2;
}

// ---- the receiving side -------------------------------------------------------------------

#define ENCRYPTED_SIZE_CSENDINFO 508 // RecieveSocket.cpp

void print_kept(const std::vector<Clip> &list)
{
	for(size_t c = 0; c < list.size(); c++)
	{
		const Clip &k = list[c];
		printf("clip desc=%s computer=%s ip=%s manual=%d respondPort=%d\n", hex_of(k.desc.c_str()).c_str(), k.computer.c_str(), k.ip.c_str(), k.manual, k.respondPort);
		for(size_t f = 0; f < k.formats.size(); f++)
		{
			const Format &fmt = k.formats[f];
			printf("format name=%s size=%zu sha256=%s\n", fmt.name.c_str(), fmt.data.size(), sha256_hex(fmt.data.data(), fmt.data.size()).c_str());
		}
	}
	printf("kept %zu\n", list.size());
}

struct Receiver
{
	Bytes in;
	size_t pos;
	std::vector<std::string> passwords; // [0] = m_csPassword, the rest = m_csNetworkPasswordArray
	long lastGood;                      // theApp.m_lLastGoodIndexForNextworkPassword
	CEncryption encryptor;              // CRecieveSocket::m_pEncryptor

	// CRecieveSocket::RecieveExactSize
	bool RecieveExactSize(Bytes &out, long lSize)
	{
		if(lSize < 0 || pos + (size_t)lSize > in.size()) return false; // "lRecieveCount == 0": the connection closed
		out.assign(in.begin() + pos, in.begin() + pos + lSize);
		pos += lSize;
		return true;
	}

	// CRecieveSocket::ReceiveEncryptedData
	bool ReceiveEncryptedData(long lInSize, Bytes &out)
	{
		Bytes input;
		out.clear();
		if(!RecieveExactSize(input, lInSize)) return false;
		long count = (long)passwords.size() - 1;
		unsigned char *pOutput = NULL;
		int nOut = 0;
		bool ok = false;
		for(long i = -2; i < count; i++)
		{
			long nIndex = i;
			//First time through try the last index that was valid
			if(i == -2)
			{
				nIndex = lastGood;
				if(nIndex == -2) continue;
			}
			std::string csPassword;
			if(nIndex == -1) csPassword = passwords[0];
			else if(nIndex >= 0 && nIndex < count) csPassword = passwords[nIndex + 1];
			else continue;

			if(encryptor.Decrypt(input.data(), (int)lInSize, csPassword.c_str(), pOutput, nOut) == FALSE)
			{
				// "Failed to Decrypt data"
			}
			else
			{
				lastGood = nIndex;
				ok = true;
				break;
			}
		}
		if(ok)
		{
			out.assign(pOutput, pOutput + nOut);
			// RecieveCSendInfo copies sizeof(CSendInfo) bytes out of a buffer of lInSize zeroed bytes.
			if(out.size() < SEND_INFO_SIZE && lInSize == ENCRYPTED_SIZE_CSENDINFO) out.resize(SEND_INFO_SIZE, 0);
			encryptor.FreeBuffer(pOutput);
		}
		return ok;
	}
};

static int session_recv(int argc, char **argv)
{
	if(argc != 4) return 2;
	Receiver r;
	r.pos = 0;
	r.lastGood = -2;
	if(!read_file(argv[2], r.in)) { fprintf(stderr, "cannot read %s\n", argv[2]); return 2; }
	{
		std::string all = argv[3];
		size_t start = 0;
		while(true)
		{
			size_t comma = all.find(',', start);
			r.passwords.push_back(all.substr(start, comma == std::string::npos ? std::string::npos : comma - start));
			if(comma == std::string::npos) break;
			start = comma + 1;
		}
	}

	std::vector<Clip> list; // m_pClipList
	Clip clip;              // m_pClip
	bool haveClip = false;
	Format cf;              // m_cf
	bool haveData = false;
	bool committed = false;

	// CServer::RunThread
	while(true)
	{
		Bytes record;
		// "if(m_Sock.RecieveCSendInfo(&info) == FALSE) break;"
		if(!r.ReceiveEncryptedData(ENCRYPTED_SIZE_CSENDINFO, record)) { printf("stopped: no CSendInfo could be read at byte %zu\n", r.pos); break; }
		si_fields info;
		if(!si_read(record.data(), &info)) { printf("stopped: m_nSize is %d\n", info.size); break; }

		bool bBreak = false;
		switch(info.type)
		{
		case SI_START: // OnStart
			clip = Clip();
			clip.desc = info.desc;
			clip.computer = info.computerName;
			clip.ip = info.ip;
			clip.manual = info.manualSend;
			clip.respondPort = info.respondPort;
			haveClip = true;
			break;
		case SI_DATA_START: // OnDataStart
			{
				cf = Format();
				cf.name = info.desc;
				haveData = false;
				Bytes data;
				// "long lInSize = info.m_lParameter1; ... m_Sock.ReceiveEncryptedData(lInSize, lOutSize); if(lpData && lOutSize > 0)"
				if(r.ReceiveEncryptedData(info.parameter1, data) && !data.empty())
				{
					cf.data = data;
					haveData = true;
				}
			}
			break;
		case SI_DATA_END: // OnDataEnd: "if(m_pClip && m_cf.m_hgData)"
			if(haveClip && haveData) { clip.formats.push_back(cf); haveData = false; }
			else printf("note: DATA_END without data\n");
			break;
		case SI_END: // OnEnd
			list.push_back(clip);
			haveClip = false;
			break;
		case SI_EXIT: // OnExit: "if(m_pClipList && m_pClipList->GetCount() > 0)" the clips are posted to the main window
			committed = !list.empty();
			bBreak = true;
			break;
		case SI_REQUEST_FILES:
			printf("note: REQUEST_FILES\n");
			list.clear();
			break;
		default:
			printf("stopped: unknown action type %d\n", info.type);
			bBreak = true;
		}
		if(bBreak) break;
	}

	if(!committed) { printf("kept nothing\n"); return 1; }
	print_kept(list);
	return 0;
}

// ---- main ---------------------------------------------------------------------------------

int main(int argc, char **argv)
{
	const char *cmd = argc > 1 ? argv[1] : "";
	if(argc == 6 && strcmp(cmd, "enc") == 0)
	{
		Bytes random, in;
		if(!from_hex(argv[3], random) || random.size() != 64) { fprintf(stderr, "need 64 random bytes in hex\n"); return 2; }
		if(!read_file(argv[4], in)) { fprintf(stderr, "cannot read %s\n", argv[4]); return 2; }
		shim_set_random(random.data(), random.size());
		CEncryption enc;
		unsigned char *out = NULL;
		int outLen = 0;
		if(!enc.Encrypt(in.data(), (int)in.size(), argv[2], out, outLen)) { fprintf(stderr, "Encrypt returned false\n"); return 1; }
		if(shim_random_used() != 64) { fprintf(stderr, "Encrypt used %zu random bytes, expected 64\n", shim_random_used()); return 2; }
		bool ok = write_file(argv[5], out, (size_t)outLen);
		enc.FreeBuffer(out);
		return ok ? 0 : 2;
	}
	if(argc == 5 && strcmp(cmd, "dec") == 0)
	{
		Bytes in;
		if(!read_file(argv[3], in)) { fprintf(stderr, "cannot read %s\n", argv[3]); return 2; }
		CEncryption enc;
		unsigned char *out = NULL;
		int outLen = 0;
		if(!enc.Decrypt(in.data(), (int)in.size(), argv[2], out, outLen)) { fprintf(stderr, "Decrypt returned false\n"); return 1; }
		bool ok = write_file(argv[4], out, (size_t)outLen);
		enc.FreeBuffer(out);
		return ok ? 0 : 2;
	}
	if(argc == 9 && strcmp(cmd, "sendinfo-start") == 0)
	{
		unsigned char record[SEND_INFO_SIZE];
		si_make_start(record, argv[3], argv[4], argv[5], atoi(argv[6]), atoi(argv[7]), atoi(argv[8]));
		return write_file(argv[2], record, sizeof(record)) ? 0 : 2;
	}
	if(argc == 6 && strcmp(cmd, "sendinfo-format") == 0)
	{
		unsigned char record[SEND_INFO_SIZE];
		si_make_format(record, atoi(argv[3]), argv[4], atoi(argv[5]));
		return write_file(argv[2], record, sizeof(record)) ? 0 : 2;
	}
	if(argc == 4 && strcmp(cmd, "sendinfo-plain") == 0)
	{
		unsigned char record[SEND_INFO_SIZE];
		si_make_plain(record, atoi(argv[3]));
		return write_file(argv[2], record, sizeof(record)) ? 0 : 2;
	}
	if(argc == 3 && strcmp(cmd, "sendinfo-dump") == 0)
	{
		Bytes in;
		if(!read_file(argv[2], in) || in.size() != SEND_INFO_SIZE) { fprintf(stderr, "need a %d-byte file\n", SEND_INFO_SIZE); return 2; }
		si_fields f;
		int ok = si_read(in.data(), &f);
		printf("size=%d type=%d version=%d ip=%s computer=%s desc=%s p1=%d p2=%d md5=%s manual=%d respondPort=%d valid=%d\n",
			f.size, f.type, f.version, hex_of(f.ip).c_str(), hex_of(f.computerName).c_str(), hex_of(f.desc).c_str(), f.parameter1, f.parameter2, hex_of(f.md5).c_str(), f.manualSend, f.respondPort, ok);
		return ok ? 0 : 1;
	}
	if(strcmp(cmd, "session-send") == 0) return session_send(argc, argv);
	if(strcmp(cmd, "session-recv") == 0) return session_recv(argc, argv);
	if(strcmp(cmd, "net-send") == 0 || strcmp(cmd, "net-recv") == 0) return net_main(argc, argv);
	if(strncmp(cmd, "files-", 6) == 0) return files_main(argc, argv);
	fprintf(stderr, "usage: see the comment at the top of harness.cpp\n");
	return 2;
}
