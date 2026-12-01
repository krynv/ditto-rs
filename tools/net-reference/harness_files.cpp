// The commands of the harness that copy files. Here Ditto's own file code does the copying:
// FileSend.cpp (CFileSend), FileRecieve.cpp (CFileRecieve) and Md5.cpp are compiled as they are
// (see build.sh), on top of the socket classes of harness_net.cpp. Written here, with the source
// lines quoted: what CClient::RequestCopiedFiles and CServer::OnRequestFiles do around them.
//
//   harness files-request <port> <password> <CF_HDROP file> <folder> [nomd5]
//       Connect to 127.0.0.1:<port> and ask for the files of that list, as a Ditto does when a
//       clip of files is pasted. They go into <folder>. Prints what RecieveFiles returns, and
//       the files with their SHA-256.
//   harness files-serve <password>[,<receive password>...] [nomd5]
//       Listen on a free port of 127.0.0.1, print "listening <port>", take one connection the
//       way a Ditto server does and send the files it asks for. (Ditto sends whichever files it
//       is asked for, and so does this: only for use on this computer.)
//   harness files-answer <out> <password> <file>...
//       Write the bytes such a server sends for these files. The random bytes of the n-th
//       message are those of session-send.
//   harness files-question <out> <password> <CF_HDROP file>
//       Write the bytes such a client sends before it waits for the answer.
#include <pthread.h>
#include <signal.h>
#include "harness.h"
#include <files_shim.h>
#include "SendSocket.h"    // Ditto's own
#include "RecieveSocket.h" // Ditto's own
#include "FileSend.h"      // Ditto's own
#include "FileRecieve.h"   // Ditto's own

static CString g_folder;
CString CGetSetOptions::GetPath(int) { return g_folder; }
BOOL CGetSetOptions::m_checkMd5 = TRUE;

// Random bytes for many messages (64 for each).
static void random_for(int messages, bool reproducible)
{
	static Bytes bytes;
	bytes.resize((size_t)messages * 64);
	FILE *f = reproducible ? NULL : fopen("/dev/urandom", "rb");
	for(size_t i = 0; i < bytes.size(); i++)
		bytes[i] = reproducible ? (unsigned char)(((i / 64) * 131 + (i % 64) * 29 + 7) % 251) : (unsigned char)fgetc(f);
	if(f) fclose(f);
	shim_set_random(bytes.data(), bytes.size());
}

// The records and the list of a request, up to where the answer is waited for: CClient::RequestCopiedFiles
static BOOL ask(CSendSocket &m_SendSocket, const Bytes &hdrop)
{
	CSendInfo Info;

	// if(m_SendSocket.SendCSendData(Info, MyEnums::START) == FALSE) break;
	if(m_SendSocket.SendCSendData(Info, MyEnums::START) == FALSE) return FALSE;

	// if(SendClipFormat(&HDropFormat) == FALSE)
	{
		CSendInfo Info;
		UCHAR* pOutput = NULL;
		int nLenOutput = 0;
		if(m_SendSocket.m_pEncryptor->Encrypt((UCHAR*)hdrop.data(), (int)hdrop.size(), CGetSetOptions::m_csPassword, pOutput, nLenOutput) == false) return FALSE;

		Info.m_lParameter1 = nLenOutput;
		strncpy(Info.m_cDesc, "CF_HDROP", sizeof(Info.m_cDesc));
		Info.m_cDesc[sizeof(Info.m_cDesc)-1] = 0;

		if(m_SendSocket.SendCSendData(Info, MyEnums::DATA_START) == FALSE) return FALSE;
		m_SendSocket.SendExactSize((char*)pOutput, nLenOutput, false);
		m_SendSocket.m_pEncryptor->FreeBuffer(pOutput);
		if(m_SendSocket.SendCSendData(Info, MyEnums::DATA_END) == FALSE) return FALSE;
	}

	if(m_SendSocket.SendCSendData(Info, MyEnums::END) == FALSE) return FALSE;
	if(m_SendSocket.SendCSendData(Info, MyEnums::REQUEST_FILES) == FALSE) return FALSE;
	return TRUE;
}

static void set_passwords(const char *list)
{
	std::string all = list;
	size_t start = 0;
	for(bool first = true; ; first = false)
	{
		size_t comma = all.find(',', start);
		std::string one = all.substr(start, comma == std::string::npos ? std::string::npos : comma - start);
		if(first) CGetSetOptions::m_csPassword = one.c_str();
		else CGetSetOptions::m_csNetworkPasswordArray.Add(one.c_str());
		if(comma == std::string::npos) break;
		start = comma + 1;
	}
}

static int files_request(int argc, char **argv)
{
	if(argc != 6 && argc != 7) return 2;
	Bytes hdrop;
	if(!read_file(argv[4], hdrop)) { fprintf(stderr, "cannot read %s\n", argv[4]); return 2; }
	set_passwords(argv[3]);
	g_folder = argv[5];
	g_folder += "\\";
	if(argc == 7) CGetSetOptions::m_checkMd5 = FALSE;
	random_for(64, false);

	// CClient::OpenConnection, always to this computer
	struct sockaddr_in server;
	SOCKET m_Connection = socket(AF_INET,SOCK_STREAM,IPPROTO_TCP);
	memset(&server, 0, sizeof(server));
	server.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	server.sin_family = AF_INET;
	server.sin_port = htons((unsigned short)atoi(argv[2]));
	if(connect(m_Connection, (struct sockaddr*)&server, sizeof(server))) { printf("Error Opening Connection\n"); return 1; }

	CFileTransferProgressDlg progress;
	CSendSocket m_SendSocket;
	m_SendSocket.SetSocket(m_Connection);
	m_SendSocket.SetProgressBar(&progress);
	if(ask(m_SendSocket, hdrop) == FALSE) { printf("Error sending data request.\n"); return 1; }

	// CFileRecieve Recieve;
	// long lRet = Recieve.RecieveFiles(m_Connection, csIP, pProgress);
	class Reciever : public CFileRecieve { public: CStringArray &files() { return m_RecievedFiles; } } Recieve;
	int lRet = Recieve.RecieveFiles(m_Connection, "127.0.0.1", &progress);
	printf("result %d\n", lRet);
	// if(lRet == TRUE) hReturn = Recieve.CreateCF_HDROPBuffer();
	for(INT_PTR i = 0; lRet == TRUE && i < Recieve.files().GetSize(); i++)
	{
		std::string path = local_path(Recieve.files()[i]);
		Bytes bytes;
		struct stat s;
		if(!read_file(path.c_str(), bytes) || stat(path.c_str(), &s) != 0) { printf("cannot read %s\n", path.c_str()); return 1; }
		printf("file %s %s %d\n", hex_of(path.c_str()).c_str(), sha256_hex(bytes.data(), bytes.size()).c_str(), (int)s.st_mtime);
	}

	// CloseConnection();
	{
		CSendInfo Info;
		m_SendSocket.SendCSendData(Info, MyEnums::EXIT);
		close(m_Connection);
	}
	return lRet == TRUE ? 0 : 1;
}

static int files_serve(int argc, char **argv)
{
	if(argc != 3 && argc != 4) return 2;
	set_passwords(argv[2]);
	if(argc == 4) CGetSetOptions::m_checkMd5 = FALSE;
	random_for(4096, false);

	// MTServerThread, on this computer only and on any free port
	sockaddr_in local;
	memset(&local, 0, sizeof(local));
	local.sin_family = AF_INET;
	local.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
	SOCKET sSocket = socket(AF_INET, SOCK_STREAM, 0);
	if(bind(sSocket,(sockaddr*)&local,sizeof(local))!=0 || listen(sSocket,10)!=0) { fprintf(stderr, "ERROR - bind or listen\n"); return 2; }
	socklen_t locallen = sizeof(local);
	getsockname(sSocket, (sockaddr*)&local, &locallen);
	printf("listening %d\n", (int)ntohs(local.sin_port));
	fflush(stdout);
	{
		fd_set readset;
		FD_ZERO(&readset);
		FD_SET(sSocket, &readset);
		struct timeval tv;
		tv.tv_sec = 30;
		tv.tv_usec = 0;
		if(select(sSocket + 1, &readset, NULL, NULL, &tv) <= 0) { printf("nobody connected\n"); return 1; }
	}
	SOCKET accepted = accept(sSocket, NULL, NULL);
	close(sSocket);

	// CServer::RunThread, as far as a request goes
	CRecieveSocket m_Sock;
	m_Sock.SetSocket(accepted);
	CSendInfo info;
	CClipList *m_pClipList = NULL;
	CClip *m_pClip = NULL;
	CClipFormat m_cf;
	bool bBreak = false;
	while(bBreak == false)
	{
		if(m_Sock.RecieveCSendInfo(&info) == FALSE) { printf("stopped: no CSendInfo could be read\n"); break; }
		switch(info.m_Type)
		{
		case MyEnums::START: // OnStart
			delete m_pClip;
			m_pClip = new CClip;
			break;
		case MyEnums::DATA_START: // OnDataStart
			{
				m_cf = CClipFormat(strcmp(info.m_cDesc, "CF_HDROP") == 0 ? CF_HDROP : 1);
				long lOutSize = 0;
				LPVOID lpData = m_Sock.ReceiveEncryptedData(info.m_lParameter1, lOutSize);
				if(lpData && lOutSize > 0)
				{
					m_cf.m_hgData = NewGlobalP(lpData, (size_t)lOutSize);
					m_Sock.FreeDecryptedData();
				}
			}
			break;
		case MyEnums::DATA_END: // OnDataEnd
			if(m_pClip && m_cf.m_hgData) m_pClip->m_Formats.Add(m_cf);
			break;
		case MyEnums::END: // OnEnd
			if(m_pClipList == NULL) m_pClipList = new CClipList;
			m_pClipList->AddTail(m_pClip);
			m_pClip = NULL;
			break;
		case MyEnums::EXIT: // OnExit
			printf("EXIT\n");
			bBreak = true;
			break;
		case MyEnums::REQUEST_FILES: // OnRequestFiles
			{
				CFileSend Send;
				BOOL bRet = Send.SendClientFiles(m_Sock.GetSocket(), m_pClipList);
				printf("SendClientFiles %d\n", bRet);
				delete m_pClipList;
				m_pClipList = NULL;
			}
			break;
		default:
			printf("stopped: unknown action type %d\n", (int)info.m_Type);
			bBreak = true;
		}
	}
	close(m_Sock.GetSocket());
	return 0;
}

// Everything that is written to one end of a pair of sockets.
static void *collect(void *pair)
{
	SOCKET from = *(SOCKET *)pair;
	Bytes *out = new Bytes;
	unsigned char buf[65536];
	ssize_t n;
	while((n = read(from, buf, sizeof(buf))) > 0) out->insert(out->end(), buf, buf + n);
	return out;
}

static int to_file(const char *path, void (*write_to)(SOCKET, char **), char **args)
{
	SOCKET pair[2];
	if(socketpair(AF_UNIX, SOCK_STREAM, 0, pair) != 0) return 2;
	pthread_t thread;
	pthread_create(&thread, NULL, collect, &pair[1]);
	random_for(4096, true);
	write_to(pair[0], args);
	close(pair[0]);
	void *collected;
	pthread_join(thread, &collected);
	Bytes *bytes = (Bytes *)collected;
	FILE *f = fopen(path, "wb");
	bool ok = f && fwrite(bytes->data(), 1, bytes->size(), f) == bytes->size();
	if(f) fclose(f);
	delete bytes;
	return ok ? 0 : 2;
}

static void write_answer(SOCKET socket, char **files)
{
	// A CF_HDROP with these paths (their letters are ASCII).
	Bytes hdrop(sizeof(DROPFILES), 0);
	((DROPFILES *)hdrop.data())->pFiles = sizeof(DROPFILES);
	((DROPFILES *)hdrop.data())->fWide = TRUE;
	for(; *files; files++)
	{
		for(const char *c = *files; *c; c++) { hdrop.push_back((unsigned char)*c); hdrop.push_back(0); }
		hdrop.push_back(0); hdrop.push_back(0);
	}
	hdrop.push_back(0); hdrop.push_back(0);
	CClipList list;
	CClip *clip = new CClip;
	clip->m_Formats.Add(CClipFormat(CF_HDROP, NewGlobalP(hdrop.data(), hdrop.size())));
	list.AddTail(clip);
	CFileSend Send;
	Send.SendClientFiles(socket, &list);
}

static Bytes g_question;
static void write_question(SOCKET socket, char **)
{
	CSendSocket m_SendSocket;
	m_SendSocket.SetSocket(socket);
	ask(m_SendSocket, g_question);
}

int files_main(int argc, char **argv)
{
	signal(SIGPIPE, SIG_IGN);
	if(strcmp(argv[1], "files-request") == 0) return files_request(argc, argv);
	if(strcmp(argv[1], "files-serve") == 0) return files_serve(argc, argv);
	if(strcmp(argv[1], "files-answer") == 0 && argc >= 5)
	{
		set_passwords(argv[3]);
		return to_file(argv[2], write_answer, argv + 4);
	}
	if(strcmp(argv[1], "files-question") == 0 && argc == 5)
	{
		set_passwords(argv[3]);
		if(!read_file(argv[4], g_question)) return 2;
		return to_file(argv[2], write_question, argv + 5);
	}
	return 2;
}
