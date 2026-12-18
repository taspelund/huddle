class packet extends base_packet;
  rand bit [7:0]     addr;
  rand bit [31:0]    data [];
  local int unsigned id;
  static int         count = 0;
  constraint size_c {
    data.size() inside {[1:16]};
  }
  function new(string name = "packet");
    super.new(name);
    id = count++;
  endfunction
  virtual function void display();
    $display("addr=%0h size=%0d", addr, data.size());
  endfunction
  extern task send(input int n);
endclass : packet

task packet::send(input int n);
  repeat (n) #1;
endtask
