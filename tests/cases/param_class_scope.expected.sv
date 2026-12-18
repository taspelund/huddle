module m;
  assign x = cls#(8)::y;
  initial begin
    `uvm_object_param_utils(c#(W))
    `uvm_component_param_utils(agent#(.W(W), .D(2)))
    obj = pkg::cls#(W, 2)::type_id::create("x");
  end
endmodule
