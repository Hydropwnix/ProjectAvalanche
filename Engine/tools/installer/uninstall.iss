{ The uninstaller. FROZEN: the one an install gets is never updated, so it knows fixed names only and nothing of what later
  versions add: the launcher, install.json, app\ and update\ in the install folder, and at its root the temporary copies
  Inno Setup leaves when a Setup is killed (is-<ten of 0-9 A-Z>.tmp, plain files). It never deletes the folder itself
  unless nothing is left in it, and never goes through a link.

  The player's own files are the installed launcher's to find and to delete, which knows them in every version:

    "Project Avalanche.exe" --uninstall-info
        lines of name=value on the standard output: answer=1, player_folder, player_bytes, and where there are game data
        that setup made: game_data, game_data_bytes
    "Project Avalanche.exe" --uninstall [--delete-game-data] [--delete-player-files]
        0 all done; 64 + 1 our links still open with it, + 2 game data left, + 4 files of the player's left;
        anything else: it did not run, and the player's files are all there }

const
  UninstallDone = 0;
  UninstallLeft = 64;
  LeftLinks = 1;
  LeftData = 2;
  LeftPlayer = 4;
  { FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT (a link, a junction) }
  AttributeFolder = $10;
  AttributeReparsePoint = $400;

var
  { The folder is an install of ours; the launcher in it answers; what it said. }
  StillOurs, LauncherAnswers: Boolean;
  DataFolder, PlayerFolder: String;
  DataBytes, PlayerBytes: Int64;
  DeleteData, DeletePlayer: Boolean;

function AppFile(const Name: String): String;
begin
  Result := ExpandConstant('{app}\') + Name;
end;

{ The same question as ssx-install's found.rs asks: our marker, else the launcher with the game. }
function IsOurs: Boolean;
var
  Marker: AnsiString;
begin
  Result := LoadStringFromFile(AppFile('install.json'), Marker) and (Pos('"project-avalanche"', String(Marker)) > 0);
  if not Result then
    Result := FileExists(AppFile('Project Avalanche.exe')) and FileExists(AppFile('app\avalanche-game.exe'));
end;

{ Whether another program has the file open, as Windows has a running program's. }
function InUse(const Path: String): Boolean;
var
  Stream: TFileStream;
begin
  Result := False;
  if FileExists(Path) then
    try
      Stream := TFileStream.Create(Path, fmOpenReadWrite or fmShareExclusive);
      Stream.Free;
    except
      Result := True;
    end;
end;

function ProgramsRun: Boolean;
var
  Found: TFindRec;
begin
  Result := InUse(AppFile('Project Avalanche.exe'));
  if not Result and FindFirst(AppFile('app\*.exe'), Found) then
    try
      repeat
        Result := InUse(AppFile('app\') + Found.Name);
      until Result or not FindNext(Found);
    finally
      FindClose(Found);
    end;
end;

function Switch(const Name: String): Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
    Result := Result or (CompareText(ParamStr(I), Name) = 0);
end;

{ The launcher asked what there is of the player's. }
procedure AskLauncher;
var
  Output: TExecOutput;
  Code: Integer;
begin
  LauncherAnswers := False;
  if not StillOurs then
    Exit;
  try
    if ExecAndCaptureOutput(AppFile('Project Avalanche.exe'), '--uninstall-info', ExpandConstant('{app}'), SW_HIDE,
      ewWaitUntilTerminated, Code, Output) then
      LauncherAnswers := (Code = 0) and not Output.Error and (Value(Output.StdOut, 'answer') = '1');
  except
    Log(GetExceptionMessage);
  end;
  if LauncherAnswers then begin
    PlayerFolder := Value(Output.StdOut, 'player_folder');
    PlayerBytes := StrToInt64Def(Value(Output.StdOut, 'player_bytes'), 0);
    DataFolder := Value(Output.StdOut, 'game_data');
    DataBytes := StrToInt64Def(Value(Output.StdOut, 'game_data_bytes'), 0);
  end else
    Log('--uninstall-info: ' + IntToStr(Code));
end;

function SizeText(const Bytes: Int64): String;
var
  Tenths: Int64;
begin
  if Bytes >= 1073741824 then begin
    Tenths := (Bytes * 10) div 1073741824;
    Result := IntToStr(Tenths div 10) + CustomMessage('Decimal') + IntToStr(Tenths mod 10) + ' GB';
  end else
    Result := IntToStr((Bytes + 1048575) div 1048576) + ' MB';
end;

{ Where the files are when nothing can say it. }
function UsualPlaces: String;
begin
  Result := ExpandConstant('{localappdata}\Project Avalanche') + #13#10 + AppFile('GameData');
end;

function AddLabel(const Form: TSetupForm; const Text: String; const Left, Top, Width: Integer): TNewStaticText;
begin
  Result := TNewStaticText.Create(Form);
  Result.Parent := Form;
  Result.AutoSize := False;
  Result.WordWrap := True;
  Result.ShowAccelChar := False;
  Result.Left := Left;
  Result.Top := Top;
  Result.Width := Width;
  Result.Caption := Text;
  Result.AdjustHeight;
end;

function AddBox(const Form: TSetupForm; const Text: String; const Left, Top, Width: Integer): TNewCheckBox;
begin
  Result := TNewCheckBox.Create(Form);
  Result.Parent := Form;
  Result.Left := Left;
  Result.Top := Top;
  Result.Width := Width;
  Result.Height := ScaleY(20);
  Result.Caption := Text;
  Result.Checked := False;
end;

{ One page: what goes besides the program. False: the player thought better of it. }
function AskPlayer: Boolean;
var
  Form: TSetupForm;
  Note: TNewStaticText;
  Data, Player: TNewCheckBox;
  Ok, Cancel: TNewButton;
  Edge, Width, Top: Integer;
begin
  Form := CreateCustomForm(ScaleX(500), ScaleY(300), False, False);
  try
    Form.Caption := CustomMessage('Remove_Title');
    Edge := ScaleX(20);
    Width := Form.ClientWidth - 2 * Edge;
    Top := ScaleY(16);
    Data := nil;
    Player := nil;
    if LauncherAnswers then begin
      Note := AddLabel(Form, CustomMessage('Remove_Text'), Edge, Top, Width);
      Top := Note.Top + Note.Height + ScaleY(16);
      if DataFolder <> '' then begin
        Data := AddBox(Form, FmtMessage(CustomMessage('Remove_Data'), [SizeText(DataBytes)]), Edge, Top, Width);
        Note := AddLabel(Form, FmtMessage(CustomMessage('Remove_Data_Note'), [DataFolder]), Edge + ScaleX(18),
          Top + ScaleY(22), Width - ScaleX(18));
      end else
        Note := AddLabel(Form, CustomMessage('Remove_Data_None'), Edge, Top, Width);
      Top := Note.Top + Note.Height + ScaleY(14);
      Player := AddBox(Form, CustomMessage('Remove_Player') + ' (' + SizeText(PlayerBytes) + ')', Edge, Top, Width);
      Note := AddLabel(Form, FmtMessage(CustomMessage('Remove_Player_Note'), [PlayerFolder]), Edge + ScaleX(18),
        Top + ScaleY(22), Width - ScaleX(18));
    end else if StillOurs then
      Note := AddLabel(Form, FmtMessage(CustomMessage('Remove_Unknown'), [UsualPlaces]), Edge, Top, Width)
    else
      Note := AddLabel(Form, FmtMessage(CustomMessage('Remove_Foreign'), [ExpandConstant('{app}')]), Edge, Top, Width);
    Top := Note.Top + Note.Height + ScaleY(20);
    Cancel := TNewButton.Create(Form);
    Cancel.Parent := Form;
    Cancel.Width := ScaleX(96);
    Cancel.Height := ScaleY(25);
    Cancel.Left := Form.ClientWidth - Edge - Cancel.Width;
    Cancel.Top := Top;
    Cancel.Caption := CustomMessage('Remove_Cancel');
    Cancel.ModalResult := mrCancel;
    Cancel.Cancel := True;
    Ok := TNewButton.Create(Form);
    Ok.Parent := Form;
    Ok.Width := Cancel.Width;
    Ok.Height := Cancel.Height;
    Ok.Left := Cancel.Left - ScaleX(8) - Ok.Width;
    Ok.Top := Top;
    Ok.Caption := CustomMessage('Remove_Button');
    Ok.ModalResult := mrOk;
    Form.ClientHeight := Top + Ok.Height + ScaleY(16);
    Form.ActiveControl := Cancel;
    Result := Form.ShowModal = mrOk;
    if Result then begin
      DeleteData := (Data <> nil) and Data.Checked;
      DeletePlayer := (Player <> nil) and Player.Checked;
    end;
  finally
    Form.Free;
  end;
end;

function InitializeUninstall: Boolean;
var
  Waited: Integer;
begin
  StillOurs := IsOurs;
  Waited := 0;
  while StillOurs and ProgramsRun do begin
    Result := False;
    if UninstallSilent then begin
      Waited := Waited + 1;
      if Waited > 60 then begin
        Log('a program of the folder runs');
        Exit;
      end;
      Sleep(1000);
    end else if MsgBox(CustomMessage('Remove_Running'), mbError, MB_RETRYCANCEL) <> IDRETRY then
      Exit;
  end;
  AskLauncher;
  if UninstallSilent then begin
    DeleteData := LauncherAnswers and Switch('/DELETEGAMEDATA');
    DeletePlayer := LauncherAnswers and Switch('/DELETEPLAYERFILES');
    Result := True;
  end else
    Result := AskPlayer;
end;

{ One of our names gone, whatever it is: a folder with everything in it, a file, or a link, whose target stays. A program
  that has just ended is held by Windows or a virus scanner for a moment. }
function Remove(const Path: String): Boolean;
var
  Tries: Integer;
begin
  for Tries := 1 to 50 do begin
    if DirExists(Path) then
      DelTree(Path, True, True, True)
    else if FileExists(Path) then
      DeleteFile(Path);
    Result := not DirExists(Path) and not FileExists(Path);
    if Result then
      Exit;
    Sleep(100);
  end;
end;

{ A plain file gone (DeleteFile takes no folder), with the patience of Remove. }
function RemoveFile(const Path: String): Boolean;
var
  Tries: Integer;
begin
  for Tries := 1 to 50 do begin
    DeleteFile(Path);
    Result := not FileExists(Path);
    if Result then
      Exit;
    Sleep(100);
  end;
end;

{ Whether Name is exactly the name Inno Setup gives a file while it writes it: is-, ten of 0-9 and A-Z, .tmp (its engine
  makes such names in one place, 0x73F440 of Setup.e64 7.1.1: two Random(36^5) in base 36). The same rule as ssx-install's
  install.rs, is_inno_temporary. Pascal Script compares texts with their case. }
function IsInnoTemporary(const Name: String): Boolean;
var
  I: Integer;
  C: Char;
begin
  Result := (Length(Name) = 17) and (Copy(Name, 1, 3) = 'is-') and (Copy(Name, 14, 4) = '.tmp');
  if Result then
    for I := 4 to 13 do begin
      C := Name[I];
      if not (((C >= '0') and (C <= '9')) or ((C >= 'A') and (C <= 'Z'))) then
        Result := False;
    end;
end;

{ Inno Setup's temporary copies at the root of the folder, which a Setup killed while it wrote the uninstaller leaves: plain
  files of exactly that name, never a folder or a link (a reparse point), never anything below. }
function RemoveInnoLeftovers: String;
var
  Found: TFindRec;
begin
  Result := '';
  if FindFirst(AppFile('is-*.tmp'), Found) then
    try
      repeat
        if IsInnoTemporary(Found.Name) and ((Found.Attributes and (AttributeFolder or AttributeReparsePoint)) = 0) then
          if not RemoveFile(AppFile(Found.Name)) then
            Result := Result + AppFile(Found.Name) + #13#10;
      until not FindNext(Found);
    finally
      FindClose(Found);
    end;
end;

procedure RemoveOurs;
var
  Names: TArrayOfString;
  Left: String;
  I: Integer;
begin
  Names := ['app', 'update', 'Project Avalanche.exe', 'install.json'];
  Left := RemoveInnoLeftovers;
  for I := 0 to GetArrayLength(Names) - 1 do
    if not Remove(AppFile(Names[I])) then
      Left := Left + AppFile(Names[I]) + #13#10;
  if Left <> '' then begin
    Log('left: ' + Left);
    SuppressibleMsgBox(FmtMessage(CustomMessage('Remove_Failed'), [Left]), mbError, MB_OK, IDOK);
  end;
end;

{ The launcher's share, while it is still there. }
procedure LauncherRemoves;
var
  Words, Left: String;
  Code: Integer;
begin
  Words := '--uninstall';
  if DeleteData then
    Words := Words + ' --delete-game-data';
  if DeletePlayer then
    Words := Words + ' --delete-player-files';
  if not Exec(AppFile('Project Avalanche.exe'), Words, ExpandConstant('{app}'), SW_HIDE, ewWaitUntilTerminated, Code) then
    Code := -1;
  Log(Words + ': ' + IntToStr(Code));
  if Code = UninstallDone then
    Exit;
  Left := '';
  if (Code < UninstallLeft) or (Code > UninstallLeft + LeftLinks + LeftData + LeftPlayer) then
    Code := UninstallLeft + LeftData + LeftPlayer;
  if DeleteData and ((Code and LeftData) <> 0) then
    Left := Left + DataFolder + #13#10;
  if DeletePlayer and ((Code and LeftPlayer) <> 0) then
    Left := Left + PlayerFolder + #13#10;
  if Left <> '' then
    SuppressibleMsgBox(FmtMessage(CustomMessage('Remove_Left'), [Left]), mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if (CurUninstallStep = usUninstall) and StillOurs then begin
    if LauncherAnswers then
      LauncherRemoves;
    RemoveOurs;
  end;
end;
